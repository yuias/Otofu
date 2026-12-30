//! Regression tests over engraved geometry.
//!
//! The engraver is a pure function of score, font and options, so its output
//! can be pinned exactly. Comparing a textual dump of the layout rather than a
//! rendered image keeps the diff readable and independent of any rasteriser,
//! while still catching every change in position, size or symbol choice.
//!
//! Run with `OTOFU_UPDATE_GOLDEN=1` to rewrite the expected files after a
//! deliberate change, then read the diff before committing it.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use otofu_drawlist::{PageSize, Point, Rect, TextAlign};
use otofu_engrave::layout::{
    Attached, Column, Mark, MarkKind, MarkRole, PathCommand, Source, StaffLayout, SystemLayout,
};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::staffpos;
use otofu_engrave::{
    BrokenWordHyphen, EndingStyle, EngraveOptions, GapFloors, HideEmptyStaves, Layout,
    LeftOpenEnding, LyricStyle, Margins, MeasureNumbers, MeasureWidthMode, PageStyle, PartNames,
    Parts, SpacingRule, StaffStyle, SystemBreaks, SystemStyle, SystemsPerPage, engrave,
    to_drawlist,
};
use otofu_engrave::{Overflow, at, bounds, targets};
use otofu_font::{FontLibrary, NominalText, SmuflFont, TextMetrics};
use otofu_model::{
    Accidental, Arpeggio, Articulation, Barline, BeamAction, Beats, Blank, Break, BreathShape,
    CaesuraShape, Chord, ChordKind, Clef, ClefShape, Degree, DegreeKind, Direction, DirectionAlign,
    DirectionKind, Duration, Enclosure, EndingStop, Event, Fermata, FermataShape, Fingering,
    GlissandoLine, Grace, GroupSymbol, Hairpin, Harmony, HarmonyNote, Id, Key, LineEnd, Lyric,
    LyricAlign, Measure, Note, NotePlacement, NoteValue, NoteheadShape, Ornament, OrnamentKind,
    Part, PartGroup, Pitch, Placement, Rest, RollDirection, Score, ScoreInfo, SlideLength, Spanner,
    SpannerKind, Staff, StemDirection, Step, Syllabic, TREMOLO_PAIR_RATIO, TimeSignature, Tremolo,
    TupletRatio, Voice,
};

/// Options pinned for the tests, independent of whatever the defaults become.
fn options() -> EngraveOptions {
    let defaults = EngraveOptions::default();
    EngraveOptions {
        page: PageStyle {
            size: PageSize::A4,
            ..defaults.page
        },
        staff: StaffStyle { space_mm: 1.75 },
        system: SystemStyle {
            justify_last: true,
            ..defaults.system
        },
        ..defaults
    }
}

/// The page's right margin, in staff spaces — where a fully justified
/// system's last measure should land exactly.
fn page_right_edge(options: &EngraveOptions) -> f32 {
    let space = options.staff.space_mm;
    options.page.size.width_mm / space - options.page.margins.right / space
}

fn load_font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    match SmuflFont::load_bravura(&assets) {
        Ok(font) => Some(font),
        Err(error) => panic!(
            "found assets at {} but could not load them: {error}",
            assets.display()
        ),
    }
}

macro_rules! font_or_skip {
    () => {
        match load_font() {
            Some(font) => font,
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

fn note(step: Step, octave: i8, value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(step, 0, octave),
        Duration::new(value),
    ))
}

fn part(measures: Vec<Measure>) -> Part {
    Part {
        source_id: "P1".into(),
        staves: vec![Staff::new(measures)],
        ..Part::default()
    }
}

/// The chord at a (staff, measure, voice, event) path in a score's first part.
fn staff_of(score: &Score, part: usize, staff: usize) -> &otofu_model::Staff {
    &score.parts[part].staves[staff]
}

fn chord_at(score: &Score, staff: usize, measure: usize, voice: usize, event: usize) -> &Chord {
    match &score.parts[0].staves[staff].measures[measure].voices[voice].events[event] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord at ({staff}, {measure}, {voice}, {event})"),
    }
}

/// The rest at a (staff, measure, voice, event) path in a score's first part.
fn rest_at(score: &Score, staff: usize, measure: usize, voice: usize, event: usize) -> &Rest {
    match &score.parts[0].staves[staff].measures[measure].voices[voice].events[event] {
        Event::Rest(rest) => rest,
        Event::Chord(_) => panic!("expected a rest at ({staff}, {measure}, {voice}, {event})"),
    }
}

/// Ties, slurs, glissandi or an octave line between two events of a score's
/// first part, by their path.
///
/// A tie or a glissando names two notes; a slur or an octave line names two
/// chords. So the ids read back depend on `kind`. Ids only exist once
/// assigned, and the spanner itself needs one too, so this brackets the push
/// between two calls to `assign_ids`; the second is a no-op for everything but
/// the spanner just added.
fn span(
    score: &mut Score,
    kind: SpannerKind,
    from: (usize, usize, usize, usize),
    to: (usize, usize, usize, usize),
) {
    score.assign_ids();
    let id_of = |score: &Score, (staff, measure, voice, event): (usize, usize, usize, usize)| {
        let chord = chord_at(score, staff, measure, voice, event);
        match kind {
            SpannerKind::Tie | SpannerKind::Glissando { .. } => chord.notes[0].id,
            SpannerKind::Slur | SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine => chord.id,
        }
    };
    let spanner = Spanner::new(kind, id_of(score, from), id_of(score, to));
    score.parts[0].spanners.push(spanner);
    score.assign_ids();
}

/// One measure of plain quarter notes in C major.
fn scale_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [Step::C, Step::D, Step::E, Step::F] {
        voice.events.push(note(step, 4, NoteValue::Quarter));
    }
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Exercises the parts of the engraver that are easy to get subtly wrong:
/// key signature placement, accidental stacking, dots, flags and rests.
fn mixed_score() -> Score {
    let mut first = Measure::new(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::Fifths(-3));
    first.attributes.time = Some(TimeSignature::new(6, 8));
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::A, 0, 5),
        Duration::dotted(NoteValue::Quarter, 1),
    )));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
    voice.events.push(note(Step::C, 4, NoteValue::Sixteenth));
    voice.events.push(note(Step::B, 3, NoteValue::Sixteenth));
    let mut chord = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Eighth));
    chord.notes.push(Note::new(Pitch::new(Step::F, 1, 4)));
    chord.notes.push(Note::new(Pitch::new(Step::B, -1, 4)));
    chord.notes[1].accidental = Some(Accidental::Sharp);
    chord.notes[2].accidental = Some(Accidental::Flat);
    voice.events.push(Event::Chord(chord));
    first.voices.push(voice);

    let mut second = Measure::new(2);
    second.attributes.clef = Some(Clef::BASS);
    second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
    second.voices.push(voice);

    Score {
        info: ScoreInfo {
            title: Some("Mixed".into()),
            subtitle: Some("a second line".into()),
            composer: Some("A Composer".into()),
            arranger: Some("An Arranger".into()),
            lyricist: Some("A Lyricist".into()),
            copyright: Some("© nobody".into()),
            ..ScoreInfo::default()
        },
        parts: vec![part(vec![first, second])],
        ..Score::default()
    }
}

/// Beam grouping and geometry: a compound metre, a run of sixteenths and a
/// lone sixteenth that can only be given a hook.
fn beamed_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(6, 8));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [Step::C, Step::E, Step::G] {
        voice.events.push(note(step, 4, NoteValue::Eighth));
    }
    voice.events.push(note(Step::B, 5, NoteValue::Sixteenth));
    voice.events.push(note(Step::A, 5, NoteValue::Sixteenth));
    voice.events.push(note(Step::G, 5, NoteValue::Eighth));
    voice.events.push(note(Step::F, 5, NoteValue::Sixteenth));
    voice.events.push(note(Step::E, 5, NoteValue::Eighth));
    voice.events.push(note(Step::D, 5, NoteValue::Sixteenth));
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A grand staff: two staves of one part, joined by a brace and by barlines,
/// with a tie carrying a note across the barline.
fn grand_staff_score() -> Score {
    let mut upper_first = Measure::new(1);
    upper_first.attributes.clef = Some(Clef::TREBLE);
    upper_first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::A, 4, NoteValue::Half));
    voice.events.push(note(Step::G, 4, NoteValue::Half));
    upper_first.voices.push(voice);

    let mut upper_second = Measure::new(2);
    upper_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::G, 4, NoteValue::Half));
    voice.events.push(note(Step::F, 4, NoteValue::Half));
    upper_second.voices.push(voice);

    let mut lower_first = Measure::new(1);
    lower_first.attributes.clef = Some(Clef::BASS);
    let mut voice = Voice::new(5);
    voice.events.push(note(Step::C, 3, NoteValue::Whole));
    lower_first.voices.push(voice);

    let mut lower_second = Measure::new(2);
    lower_second.right_barline = Barline::Final;
    let mut voice = Voice::new(5);
    voice.events.push(note(Step::G, 2, NoteValue::Whole));
    lower_second.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            abbreviation: None,
            staves: vec![
                Staff::new(vec![upper_first, upper_second]),
                Staff::new(vec![lower_first, lower_second]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Tie, (0, 0, 0, 1), (0, 1, 0, 0));
    score
}

/// Chords whose notes stand a second apart, which have to straddle the stem.
fn cluster_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(2, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);

    // Low in the staff, so the stem points up and the upper note moves across.
    let mut low = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Quarter));
    low.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    low.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    voice.events.push(Event::Chord(low));

    // High in the staff, so the stem points down and the lower note moves.
    let mut high = Chord::single(
        Pitch::new(Step::E, 0, 5),
        Duration::dotted(NoteValue::Quarter, 1),
    );
    high.notes.push(Note::new(Pitch::new(Step::F, 1, 5)));
    high.notes[1].accidental = Some(Accidental::Sharp);
    voice.events.push(Event::Chord(high));

    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Triplets: one beamed, which needs only a number, and one of quarters,
/// which needs a bracket too.
fn tuplet_score() -> Score {
    let ratio = TupletRatio::new(3, 2);
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(2, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);

    for (index, step) in [Step::C, Step::D, Step::E].into_iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, 5),
            Duration::new(NoteValue::Eighth).with_tuplet(ratio),
        );
        chord.tuplet_start = index == 0;
        chord.tuplet_stop = index == 2;
        voice.events.push(Event::Chord(chord));
    }
    for (index, step) in [Step::G, Step::F, Step::E].into_iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, 4),
            Duration::new(NoteValue::Quarter).with_tuplet(ratio),
        );
        chord.tuplet_start = index == 0;
        chord.tuplet_stop = index == 2;
        voice.events.push(Event::Chord(chord));
    }

    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Two voices sharing a staff: their stems and their rests have to part
/// company.
fn two_voice_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(2, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    upper.events.push(note(Step::G, 5, NoteValue::Quarter));
    upper
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    measure.voices.push(upper);

    let mut lower = Voice::new(2);
    lower
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    lower.events.push(note(Step::C, 4, NoteValue::Quarter));
    measure.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A chord that asks for a stem the beam over it will not give it.
///
/// Two voices share the staff, so the accidentals of a chord holding a second
/// are inset to clear the notehead that sits across the stem — and which side
/// that is depends on the direction the chord ends up with rather than the one
/// it asked for. The upper voice's beam commits the run to stems up whatever
/// the chord under it wrote down.
fn beamed_override_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(2, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    // A second, with an accidental on each note so that both are stacked and
    // the inset shows in where the stack starts.
    let mut second = Chord::single(Pitch::new(Step::C, 1, 5), Duration::new(NoteValue::Eighth));
    second.notes[0].accidental = Some(Accidental::Sharp);
    second.notes.push(Note::new(Pitch::new(Step::D, 1, 5)));
    second.notes[1].accidental = Some(Accidental::Sharp);
    // Asked for, and the beam will overrule it.
    second.stem = StemDirection::Down;
    upper.events.push(Event::Chord(second));
    upper.events.push(note(Step::E, 5, NoteValue::Eighth));
    upper.events.push(note(Step::F, 5, NoteValue::Eighth));
    upper.events.push(note(Step::G, 5, NoteValue::Eighth));
    measure.voices.push(upper);

    // The lower voice sounds an accidental at the same moment, so the two
    // share one stack. An inset is a difference between the chords of a
    // moment, so it shows nowhere until a second chord is there to differ
    // from.
    let mut lower = Voice::new(2);
    let mut under = Chord::single(Pitch::new(Step::B, -1, 3), Duration::new(NoteValue::Half));
    under.notes[0].accidental = Some(Accidental::Flat);
    lower.events.push(Event::Chord(under));
    measure.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Dynamics under the staff and an instruction above it, which have to line up
/// on one row clear of the notes rather than follow them up and down.
///
/// The second staff is what a dynamic under the first has to stay clear of: on
/// a grand staff the row belongs in the gap between the hands.
fn direction_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    for (step, octave, directions) in [
        (
            Step::C,
            5,
            vec![
                Direction {
                    kind: DirectionKind::Words {
                        text: "Andante".into(),
                        italic: true,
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
                    kind: DirectionKind::Dynamic("pp".into()),
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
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
                    kind: DirectionKind::PedalDown { line: true },
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
            ],
        ),
        (Step::G, 5, Vec::new()),
        // Far above the staff, so the row below it must not follow.
        (
            Step::E,
            6,
            vec![
                Direction {
                    kind: DirectionKind::HairpinStop { number: 1 },
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
                Direction {
                    kind: DirectionKind::PedalChange,
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
            ],
        ),
        (
            Step::C,
            5,
            vec![
                // Asked for the side dynamics do not normally take.
                Direction {
                    kind: DirectionKind::Dynamic("sfz".into()),
                    placement: Some(Placement::Above),
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
                // Comes up here, having gone down on the first note and been
                // retaken on the third.
                Direction {
                    kind: DirectionKind::PedalUp,
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
                // Opens here and is never closed, so it runs to the edge.
                Direction {
                    kind: DirectionKind::HairpinStart {
                        number: 2,
                        shape: Hairpin::Diminuendo,
                    },
                    placement: Some(Placement::Above),
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
            ],
        ),
    ] {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.directions = directions;
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);

    // A left hand reaching well above its own staff, into the band the row
    // under the right hand wants: the gap between the hands opens until the
    // row fits above these notes instead of being centred onto them.
    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.attributes.key = Some(Key::C_MAJOR);
    lower.attributes.time = Some(TimeSignature::new(4, 4));
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [Step::C, Step::E, Step::G, Step::C] {
        voice.events.push(note(step, 4, NoteValue::Quarter));
    }
    lower.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: None,
            abbreviation: None,
            staves: vec![Staff::new(vec![measure]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// A pedal the source asks for above the staff, which is where an organ part
/// or a piano part with a singer under it puts one.
///
/// A dynamic goes above with it so that the pedal takes a row of its own
/// rather than the dynamics' baseline, which is the case the hooks and the
/// room reserved for them are both decided by.
fn pedal_above_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let above = |kind: DirectionKind| Direction {
        kind,
        placement: Some(Placement::Above),
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let mut voice = Voice::new(1);
    for (step, directions) in [
        (
            Step::C,
            vec![
                above(DirectionKind::Dynamic("mf".into())),
                above(DirectionKind::PedalDown { line: true }),
            ],
        ),
        (Step::E, Vec::new()),
        (Step::G, vec![above(DirectionKind::PedalChange)]),
        (Step::E, vec![above(DirectionKind::PedalUp)]),
    ] {
        let mut chord = Chord::single(Pitch::new(step, 0, 5), Duration::new(NoteValue::Quarter));
        chord.directions = directions;
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Two bars of quarter notes with line brackets: "CII" with a bracket above
/// that starts after the words and turns down at its stop, and a bare bracket
/// below the staff in the second bar.
fn words_bracket_score() -> Score {
    let direction = |kind: DirectionKind, placement: Option<Placement>| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let mut measures = Vec::new();
    for number in 1..=2 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        } else {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        for quarter in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
            chord.directions = match (number, quarter) {
                (1, 0) => vec![
                    direction(
                        DirectionKind::Words {
                            text: "CII".into(),
                            italic: false,
                            bold: false,
                            size: None,
                        },
                        Some(Placement::Above),
                    ),
                    direction(
                        DirectionKind::BracketStart {
                            number: 1,
                            end: LineEnd::None,
                            dashed: false,
                        },
                        Some(Placement::Above),
                    ),
                ],
                (2, 0) => vec![direction(
                    DirectionKind::BracketStart {
                        number: 2,
                        end: LineEnd::None,
                        dashed: false,
                    },
                    Some(Placement::Below),
                )],
                (2, 2) => vec![direction(
                    DirectionKind::BracketStop {
                        number: 1,
                        end: LineEnd::Down,
                    },
                    None,
                )],
                (2, 3) => vec![direction(
                    DirectionKind::BracketStop {
                        number: 2,
                        end: LineEnd::None,
                    },
                    None,
                )],
                _ => Vec::new(),
            };
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// Two bars of quarter notes with lines of dashes: words extended by dashes
/// above the staff and closed with no placement of their own, and a bare line
/// of dashes below the staff in the second bar.
fn words_dashes_score() -> Score {
    let direction = |kind: DirectionKind, placement: Option<Placement>| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let mut measures = Vec::new();
    for number in 1..=2 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        } else {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        for quarter in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
            chord.directions = match (number, quarter) {
                (1, 0) => vec![
                    direction(
                        DirectionKind::Words {
                            text: "cresc.".into(),
                            italic: true,
                            bold: false,
                            size: None,
                        },
                        Some(Placement::Above),
                    ),
                    direction(
                        DirectionKind::DashesStart { number: 1 },
                        Some(Placement::Above),
                    ),
                ],
                (2, 0) => vec![direction(
                    DirectionKind::DashesStart { number: 2 },
                    Some(Placement::Below),
                )],
                (2, 2) => vec![direction(DirectionKind::DashesStop { number: 1 }, None)],
                (2, 3) => vec![direction(DirectionKind::DashesStop { number: 2 }, None)],
                _ => Vec::new(),
            };
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A tempo mark, an expression mark and a dynamic written on one note above a
/// two-staff part, one tier each in the order the source drew them, and a lone
/// dynamic in the next bar that overlaps nothing and keeps the row's baseline.
fn directions_in_tiers_score() -> Score {
    let above = |kind: DirectionKind, height: i32| Direction {
        kind,
        placement: Some(Placement::Above),
        source_height: Some(height),
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let upper = |number: u32, directions: Vec<Direction>| {
        let mut measure = Measure::new(number);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Whole));
        chord.directions = directions;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        measure
    };
    let lower = |number: u32| {
        let mut measure = Measure::new(number);
        measure.attributes.clef = Some(Clef::BASS);
        if number == 2 {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(5);
        voice.events.push(note(Step::C, 3, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let first = upper(
        1,
        vec![
            above(DirectionKind::Dynamic("pp".into()), 10),
            above(
                DirectionKind::Words {
                    text: "Alla Marcia".into(),
                    italic: false,
                    bold: true,
                    size: None,
                },
                45,
            ),
            above(
                DirectionKind::Words {
                    text: "Durchaus".into(),
                    italic: true,
                    bold: false,
                    size: None,
                },
                25,
            ),
        ],
    );
    let mut second = upper(2, vec![above(DirectionKind::Dynamic("mf".into()), 10)]);
    second.right_barline = Barline::Final;
    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            abbreviation: None,
            staves: vec![
                Staff::new(vec![first, second]),
                Staff::new(vec![lower(1), lower(2)]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// A hairpin whose closing mark asks for the side its opening one did not.
///
/// Sources do this: a placement written on one end and not the other, or
/// written differently on each. The wedge is drawn where it opened, so a word
/// standing above the staff should not be pushed away to make room for one
/// that is never drawn there.
fn crossed_hairpin_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    for (step, directions) in [
        (
            Step::C,
            vec![
                Direction {
                    kind: DirectionKind::Words {
                        text: "poco".into(),
                        italic: true,
                        bold: false,
                        size: None,
                    },
                    placement: Some(Placement::Above),
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
                // Opens below, where a hairpin goes unless it is told
                // otherwise.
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
            ],
        ),
        (Step::E, Vec::new()),
        (Step::G, Vec::new()),
        (
            Step::E,
            vec![Direction {
                kind: DirectionKind::HairpinStop { number: 1 },
                placement: Some(Placement::Above),
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }],
        ),
    ] {
        let mut chord = Chord::single(Pitch::new(step, 0, 5), Duration::new(NoteValue::Quarter));
        chord.directions = directions;
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Enough measures to break into several systems, which is the only way a
/// measure number gets printed at all.
fn many_measure_score() -> Score {
    let mut measures = Vec::new();
    for number in 1..=24u32 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == 24 {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::B, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A title too long for the text block is set smaller rather than running off
/// both edges of the page.
#[test]
fn a_title_too_long_for_the_page_is_set_to_fit() {
    let font = font_or_skip!();
    let mut score = many_measure_score();
    score.info.title = Some("An excerpt from a cantata whose title runs on ".repeat(4));
    let options = options();
    let layout = engrave(&score, &font, &NominalText, &options);
    let page = &layout.pages[0];
    let title = page
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::Heading => Some(text.clone()),
            _ => None,
        })
        .expect("the title is drawn");
    let wide = NominalText.width(&title.content, false, false) * title.size;
    let system = &page.systems[0];
    let text_block = system.right - (options.page.margins.left / page.staff_space_mm);
    assert!(
        title.size < options.heading.title_size,
        "premise: the title should have been set smaller"
    );
    assert!(
        wide <= text_block + 1e-3,
        "the title ({wide} wide) should fit the text block ({text_block})"
    );
}

/// A rights line, composer, lyricist or arranger too long for the text block is
/// set smaller rather than running off the page, and the lyricist and composer
/// who share a line do not run into each other.
#[test]
fn credits_and_a_rights_line_too_long_for_the_page_are_set_to_fit() {
    let font = font_or_skip!();
    let mut score = many_measure_score();
    let long = |what: &str| format!("{what} with a name that runs on and on ").repeat(5);
    score.info.copyright = Some(long("Copyright"));
    score.info.composer = Some(long("Composer"));
    score.info.lyricist = Some(long("Lyricist"));
    score.info.arranger = Some(long("Arranger"));
    let options = options();
    let layout = engrave(&score, &font, &NominalText, &options);
    let page = &layout.pages[0];
    let block_left = options.page.margins.left / page.staff_space_mm;
    let block_right =
        (options.page.size.width_mm - options.page.margins.right) / page.staff_space_mm;
    let extent = |content: &str, nominal: f32| {
        let text = page
            .marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.content == content => Some(text.clone()),
                _ => None,
            })
            .expect("the line is drawn");
        let wide = NominalText.width(&text.content, false, false) * text.size;
        let (from, to) = match text.align {
            TextAlign::Start => (text.position.x, text.position.x + wide),
            TextAlign::Center => (text.position.x - 0.5 * wide, text.position.x + 0.5 * wide),
            TextAlign::End => (text.position.x - wide, text.position.x),
        };
        assert!(
            text.size < nominal,
            "premise: {content:?} should have been set smaller"
        );
        assert!(
            from >= block_left - 1e-3 && to <= block_right + 1e-3,
            "{content:?} ({from} to {to}) should fit the text block ({block_left} to {block_right})"
        );
        (from, to)
    };
    let style = options.heading;
    extent(score.info.copyright.as_ref().unwrap(), style.copyright_size);
    extent(score.info.arranger.as_ref().unwrap(), style.credit_size);
    let (_, lyricist_end) = extent(score.info.lyricist.as_ref().unwrap(), style.credit_size);
    let (composer_start, _) = extent(score.info.composer.as_ref().unwrap(), style.credit_size);
    assert!(
        lyricist_end < composer_start,
        "the lyricist (to {lyricist_end}) should end before the composer starts ({composer_start})"
    );
}

/// Ninety bars of eight eighths on a treble staff, with or without a rights
/// line: enough to run past one page.
fn long_score(rights: bool) -> Score {
    let mut measures = Vec::new();
    for number in 1..=90u32 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        let mut voice = Voice::new(1);
        for _ in 0..8 {
            voice.events.push(note(Step::B, 4, NoteValue::Eighth));
        }
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo {
            copyright: rights.then(|| "© nobody".into()),
            ..ScoreInfo::default()
        },
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// The rights line hangs in the bottom margin, so a first page that is not the
/// last is spread over the same height with it as without it.
#[test]
fn the_rights_line_takes_no_room_from_a_spread_first_page() {
    let font = font_or_skip!();
    // Pinned open: packing brings the score onto one page, and the last page
    // is not spread, so there would be no spread first page to check.
    let mut options = options();
    no_packing(&mut options);
    let with = engrave(&long_score(true), &font, &NominalText, &options);
    let without = engrave(&long_score(false), &font, &NominalText, &options);
    assert!(
        with.pages.len() > 1,
        "premise: the score runs past one page"
    );
    assert_eq!(with.pages.len(), without.pages.len());

    let tops = |layout: &otofu_engrave::layout::Layout| -> Vec<f32> {
        layout.pages[0]
            .systems
            .iter()
            .flat_map(|system| system.staves.iter().map(|staff| staff.top))
            .collect()
    };
    let (with_tops, without_tops) = (tops(&with), tops(&without));
    assert_eq!(with_tops.len(), without_tops.len());
    for (a, b) in with_tops.iter().zip(&without_tops) {
        assert!(
            (a - b).abs() < 1e-4,
            "staff tops {with_tops:?} should match {without_tops:?}"
        );
    }
}

/// A first page that is not the last is spread to fill its height; the rights
/// line hangs below the text block and below whatever ink the page carries.
#[test]
fn a_spread_first_page_keeps_its_systems_above_the_rights_line() {
    let font = font_or_skip!();
    let mut options = options();
    no_packing(&mut options);
    let layout = engrave(&long_score(true), &font, &NominalText, &options);
    assert!(
        layout.pages.len() > 1,
        "premise: the score runs past one page"
    );

    let first = &layout.pages[0];
    let rights = first
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content.starts_with('©') => Some(text.position.y),
            _ => None,
        })
        .expect("the first page carries the rights line");
    let cap_top = rights - options.heading.copyright_size;
    let text_block_bottom =
        (options.page.size.height_mm - options.page.margins.bottom) / first.staff_space_mm;
    let paper_height = options.page.size.height_mm / first.staff_space_mm;
    let metrics = Metrics::new(&font, &NominalText);
    let lowest_ink = first
        .systems
        .iter()
        .flat_map(|system| system.marks())
        .map(|mark| bounds(mark, &metrics).bottom)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        cap_top >= text_block_bottom + 1.0 - 1e-3,
        "the rights line's capitals ({cap_top}) should stand 1 sp under the text block ({text_block_bottom})"
    );
    assert!(
        cap_top >= lowest_ink + 0.5 - 1e-3,
        "the rights line's capitals ({cap_top}) should clear the page's lowest ink ({lowest_ink})"
    );
    assert!(
        rights <= paper_height,
        "the rights line's baseline ({rights}) should be on the paper ({paper_height})"
    );
}

/// A score of `count` measures, each a bar of one whole note, so that every
/// system's natural width is a predictable multiple of one bar's width.
fn narrow_measure_score(count: u32) -> Score {
    let mut measures = Vec::new();
    for number in 1..=count {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::B, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A score for the `hide_empty_staves` goldens: four single-staff parts and
/// one two-staff part, `COUNT` bars of whole notes so a default A4 page
/// breaks it into three systems.
///
/// Part 2 rests throughout on a full-measure rest, with a dynamic on some of
/// them to check that a direction on a rest does not keep an empty staff from
/// hiding. The two-staff part's second staff rests everywhere but bar 1, so
/// its part never counts as empty (the first staff always plays) while its
/// own staff is empty in every system but the one holding bar 1.
///
/// `hidden_until`, when given, marks part 2's bars up to and including that
/// number as hidden by the source; later bars carry no mark.
fn hide_empty_score(hidden_until: Option<u32>) -> Score {
    const COUNT: u32 = 24;

    let sounding = |number: u32, first: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::C, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let resting = |number: u32, first: bool, dynamic: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let rest = if dynamic {
            Rest {
                directions: vec![Direction {
                    kind: DirectionKind::Dynamic("mp".into()),
                    placement: None,
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                }],
                ..Rest::new(Duration::Measure)
            }
        } else {
            Rest::new(Duration::Measure)
        };
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(rest));
        measure.voices.push(voice);
        measure
    };

    let part1: Vec<Measure> = (1..=COUNT).map(|n| sounding(n, n == 1)).collect();
    let mut part2: Vec<Measure> = (1..=COUNT)
        .map(|n| resting(n, n == 1, n % 6 == 0))
        .collect();
    if let Some(until) = hidden_until {
        for measure in &mut part2 {
            measure.hidden_in_source = measure.number <= until;
        }
    }
    let part3: Vec<Measure> = (1..=COUNT).map(|n| sounding(n, n == 1)).collect();
    let part4: Vec<Measure> = (1..=COUNT).map(|n| sounding(n, n == 1)).collect();
    let piano_upper: Vec<Measure> = (1..=COUNT).map(|n| sounding(n, n == 1)).collect();
    let piano_lower: Vec<Measure> = (1..=COUNT)
        .map(|n| {
            if n == 1 {
                sounding(n, true)
            } else {
                resting(n, false, false)
            }
        })
        .collect();

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![
            Part {
                source_id: "P1".into(),
                name: Some("Flute".into()),
                staves: vec![Staff::new(part1)],
                ..Part::default()
            },
            Part {
                source_id: "P2".into(),
                name: Some("Oboe".into()),
                staves: vec![Staff::new(part2)],
                ..Part::default()
            },
            Part {
                source_id: "P3".into(),
                name: Some("Clarinet".into()),
                staves: vec![Staff::new(part3)],
                ..Part::default()
            },
            Part {
                source_id: "P4".into(),
                name: Some("Bassoon".into()),
                staves: vec![Staff::new(part4)],
                ..Part::default()
            },
            Part {
                source_id: "P5".into(),
                name: Some("Piano".into()),
                staves: vec![Staff::new(piano_upper), Staff::new(piano_lower)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A bracketed family of three parts and a braced family of two, `COUNT`
/// bars of whole notes as in `hide_empty_score`. Each family's second and
/// (for the bracket) third part rest throughout but bar 1, so under
/// `Always` a later system leaves each family with one visible member — the
/// case a bracket and a brace disagree on.
fn hide_empty_groups_score() -> Score {
    const COUNT: u32 = 24;

    let measure = |number: u32, first: bool, resting: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(if resting {
            Event::Rest(Rest::new(Duration::Measure))
        } else {
            note(Step::C, 4, NoteValue::Whole)
        });
        measure.voices.push(voice);
        measure
    };
    let sounding: Vec<Measure> = (1..=COUNT).map(|n| measure(n, n == 1, false)).collect();
    let rests_after_first: Vec<Measure> = (1..=COUNT).map(|n| measure(n, n == 1, n != 1)).collect();

    let named = |id: &str, name: &str, measures: Vec<Measure>| Part {
        source_id: id.into(),
        name: Some(name.into()),
        staves: vec![Staff::new(measures)],
        ..Part::default()
    };

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![
            named("P1", "Violin I", sounding.clone()),
            named("P2", "Violin II", rests_after_first.clone()),
            named("P3", "Viola", rests_after_first.clone()),
            named("P4", "Flute I", sounding),
            named("P5", "Flute II", rests_after_first),
        ],
        groups: vec![
            PartGroup {
                first: 0,
                end: 3,
                symbol: GroupSymbol::Bracket,
                name: Some("Strings".into()),
                ..PartGroup::default()
            },
            PartGroup {
                first: 3,
                end: 5,
                symbol: GroupSymbol::Brace,
                name: Some("Flutes".into()),
                ..PartGroup::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A one-staff "Voice" part, hidden by the source in every bar it holds, and
/// a two-staff "Piano" part that always plays — `count` bars of whole notes,
/// so a default A4 page still breaks it into several systems.
///
/// Built to exercise `PartNames::WhenSeveral`: with the voice hidden in
/// every system, the piano is the only staff a system ever shows, and
/// whether it is named still has to be decided from the whole score (two
/// parts), not from what one system happens to leave visible.
fn hidden_voice_and_piano_score(count: u32) -> Score {
    let sounding = |number: u32, first: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == count {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::C, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let resting_hidden = |number: u32, first: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == count {
            measure.right_barline = Barline::Final;
        }
        measure.hidden_in_source = true;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };

    let voice_part: Vec<Measure> = (1..=count).map(|n| resting_hidden(n, n == 1)).collect();
    let piano_upper: Vec<Measure> = (1..=count).map(|n| sounding(n, n == 1)).collect();
    let piano_lower: Vec<Measure> = (1..=count).map(|n| sounding(n, n == 1)).collect();

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![
            Part {
                source_id: "P1".into(),
                name: Some("Voice".into()),
                staves: vec![Staff::new(voice_part)],
                ..Part::default()
            },
            Part {
                source_id: "P2".into(),
                name: Some("Piano".into()),
                abbreviation: Some("Pno.".into()),
                staves: vec![Staff::new(piano_upper), Staff::new(piano_lower)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A measure packed with `count` notes of `value`, wide enough to be
/// noticeably busier than a bar of one whole note.
fn busy_measure(number: u32, first: bool, count: u32, value: NoteValue) -> Measure {
    let mut measure = Measure::new(number);
    if first {
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
    }
    let mut voice = Voice::new(1);
    for _ in 0..count {
        voice.events.push(note(Step::B, 4, value));
    }
    measure.voices.push(voice);
    measure
}

/// A measure holding nothing but one whole note, as narrow as a bar gets.
fn sparse_measure(number: u32, first: bool) -> Measure {
    let mut measure = Measure::new(number);
    if first {
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
    }
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Whole));
    measure.voices.push(voice);
    measure
}

/// One busy bar followed by two sparse ones, all fitting on a single system:
/// content different enough that `MeasureWidthMode::Equal` and the default
/// proportional mode disagree on how the system's width should be shared, but
/// not so busy that the first bar cannot fit an equal share.
fn mixed_content_score() -> Score {
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![
            busy_measure(1, true, 8, NoteValue::Eighth),
            sparse_measure(2, false),
            sparse_measure(3, false),
        ])],
        ..Score::default()
    }
}

/// One very busy bar — too wide for an equal third of the system — followed
/// by two sparse ones.
fn crowded_mixed_content_score() -> Score {
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![
            busy_measure(1, true, 16, NoteValue::Sixteenth),
            sparse_measure(2, false),
            sparse_measure(3, false),
        ])],
        ..Score::default()
    }
}

/// The very busy bar alone, on a page too narrow to stretch it at all — the
/// natural width it would keep if its share left it crowded.
fn lone_crowded_measure_score() -> Score {
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![busy_measure(1, true, 16, NoteValue::Sixteenth)])],
        ..Score::default()
    }
}

/// The width a score's first measure takes with nothing to stretch it —
/// forced by a page too narrow for even the natural width to fill.
fn natural_width_of(score: &Score, font: &SmuflFont) -> f32 {
    let mut opts = options();
    opts.page.size = PageSize::new(20.0, 297.0);
    opts.page.margins = Margins {
        top: 20.0,
        right: 2.0,
        bottom: 20.0,
        left: 2.0,
    };
    // The narrow page alone no longer guarantees factor 1: below
    // `SystemStyle::least_stretch` a lone too-wide measure would rather
    // compress than sit at its true natural width, which is the one thing
    // this helper is asked for.
    opts.system.least_stretch = 1.0;
    let layout = engrave(score, font, &NominalText, &opts);
    let measure = &layout.pages[0].systems[0].staves[0].measures[0];
    measure.right - measure.left
}

/// A sung line: two verses, a word broken over two notes, and a syllable held
/// on to the end.
fn song_score() -> Score {
    let sung = |step: Step, text: &str, syllabic: Syllabic, second: &str, extend: bool| {
        let mut chord = match note(step, 4, NoteValue::Quarter) {
            Event::Chord(chord) => chord,
            Event::Rest(_) => unreachable!("a note is a chord"),
        };
        chord.lyrics.push(Lyric {
            number: 1,
            text: text.into(),
            syllabic,
            extend,
            align: LyricAlign::Center,
        });
        chord.lyrics.push(Lyric {
            number: 2,
            text: second.into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
        Event::Chord(chord)
    };

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(sung(Step::C, "Sing", Syllabic::Begin, "One", false));
    voice
        .events
        .push(sung(Step::D, "ing", Syllabic::End, "Two", false));
    voice
        .events
        .push(sung(Step::E, "words", Syllabic::Single, "Three", false));
    voice
        .events
        .push(sung(Step::F, "held", Syllabic::Single, "Four", true));
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A sung staff with three verses over a second staff whose run of high,
/// beamed notes carries ledger lines well above its own top line — the gap
/// between the two staves is a fixed distance, blind to either staff's own
/// ink, so the last verse can land on ink reaching up out of the staff below.
fn verse_over_high_ledgered_notes_score() -> Score {
    let mut sung = Measure::new(1);
    sung.attributes.clef = Some(Clef::TREBLE);
    sung.attributes.key = Some(Key::C_MAJOR);
    sung.attributes.time = Some(TimeSignature::new(4, 4));
    sung.right_barline = Barline::Final;
    let mut chord = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Whole));
    for number in 1..=3 {
        chord.lyrics.push(Lyric {
            number,
            text: "La".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
    }
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(chord));
    sung.voices.push(voice);

    let high = |step: Step, octave: i8| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Eighth),
        ))
    };
    let mut played = Measure::new(1);
    played.attributes.clef = Some(Clef::TREBLE);
    played.attributes.key = Some(Key::C_MAJOR);
    played.attributes.time = Some(TimeSignature::new(4, 4));
    played.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(high(Step::B, 5));
    voice.events.push(high(Step::C, 6));
    voice.events.push(high(Step::D, 6));
    voice.events.push(high(Step::E, 6));
    voice.events.push(note(Step::C, 5, NoteValue::Half));
    played.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![
            Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(vec![sung])],
                ..Part::default()
            },
            Part {
                source_id: "P2".into(),
                staves: vec![Staff::new(vec![played])],
                ..Part::default()
            },
        ],
        ..Score::default()
    }
}

/// Two voices writing accidentals at the same moment.
///
/// Beat by beat: two within a sixth of each other, which have to take separate
/// columns; two far enough apart to share one; two more in separate columns
/// where the lower voice's chord holds a second, so its accidentals measure
/// from a notehead further left than the other voice's; and the same again with
/// the displaced voice taking the rightmost column, which is the arrangement
/// where a shared grid over two origins would have left the two on top of each
/// other.
fn cross_voice_accidental_score() -> Score {
    let sharp = |step: Step, octave: i8| {
        let mut chord = Chord::single(
            Pitch::new(step, 1, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.notes[0].accidental = Some(Accidental::Sharp);
        Event::Chord(chord)
    };
    // A second, the lower note of which carries the accidental.
    let second = |step: Step, octave: i8, upper: Step| {
        let mut chord = Chord::single(
            Pitch::new(step, 1, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.notes[0].accidental = Some(Accidental::Sharp);
        chord.notes.push(Note::new(Pitch::new(upper, 0, octave)));
        Event::Chord(chord)
    };

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    upper.events.push(sharp(Step::F, 5));
    upper.events.push(sharp(Step::E, 5));
    upper.events.push(sharp(Step::A, 5));
    upper.events.push(sharp(Step::D, 5));
    measure.voices.push(upper);

    let mut lower = Voice::new(2);
    lower.events.push(sharp(Step::A, 4));
    lower.events.push(sharp(Step::B, 3));
    lower.events.push(second(Step::C, 5, Step::D));
    lower.events.push(second(Step::G, 5, Step::A));
    measure.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Grace notes before the notes they ornament.
///
/// One with a stroke through its stem, a pair beamed together, and a pair on
/// the first note of the measure — which is where a grace has to share the room
/// with the clef and key the system opens with.
fn grace_score() -> Score {
    let ornamented = |step: Step, graces: Vec<Grace>| {
        let mut chord = Chord::single(Pitch::new(step, 0, 5), Duration::new(NoteValue::Quarter));
        chord.graces = graces;
        Event::Chord(chord)
    };
    let sharpened = |step: Step, value: NoteValue| {
        let mut grace = Grace::single(Pitch::new(step, 1, 5), value);
        grace.notes[0].accidental = Some(Accidental::Sharp);
        grace
    };

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    // On the first note, so its graces stand where the clef and key already are.
    voice.events.push(ornamented(
        Step::C,
        vec![Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth)],
    ));
    voice.events.push(ornamented(Step::E, {
        let mut slashed = Grace::single(Pitch::new(Step::D, 0, 5), NoteValue::Eighth);
        slashed.slash = true;
        vec![slashed]
    }));
    voice.events.push(ornamented(
        Step::G,
        vec![
            sharpened(Step::F, NoteValue::Sixteenth),
            Grace::single(Pitch::new(Step::G, 0, 5), NoteValue::Sixteenth),
        ],
    ));
    voice.events.push(ornamented(Step::A, Vec::new()));
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Cue notes of several kinds in one bar, none of them beamed: a cue eighth
/// stands before a rest, so metrical beaming joins nothing and it keeps its
/// flag. The last eighth is full size, as a control.
fn cue_score() -> Score {
    let cue = |step: Step, alter: i8, octave: i8, duration: Duration| {
        let mut chord = Chord::single(Pitch::new(step, alter, octave), duration);
        chord.cue = true;
        chord
    };
    let mut sharpened = cue(Step::C, 1, 5, Duration::new(NoteValue::Quarter));
    sharpened.notes[0].accidental = Some(Accidental::Sharp);

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(sharpened));
    voice.events.push(Event::Chord(cue(
        Step::A,
        0,
        5,
        Duration::new(NoteValue::Eighth),
    )));
    voice.events.push(Event::Rest(Rest {
        cue: true,
        ..Rest::new(Duration::new(NoteValue::Eighth))
    }));
    voice.events.push(Event::Chord(cue(
        Step::C,
        0,
        6,
        Duration::dotted(NoteValue::Quarter, 1),
    )));
    voice.events.push(note(Step::E, 4, NoteValue::Eighth));
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Three beamed groups in one bar of five beats: four cue sixteenths, four
/// full eighths, and two cue eighths joined to two full ones.
fn cue_beams_score() -> Score {
    let group = |notes: &[(Step, i8, NoteValue, bool)]| -> Vec<Event> {
        notes
            .iter()
            .enumerate()
            .map(|(index, &(step, octave, value, cue))| {
                let mut chord = Chord::single(Pitch::new(step, 0, octave), Duration::new(value));
                chord.cue = cue;
                chord.beams = vec![match index {
                    0 => BeamAction::Begin,
                    last if last == notes.len() - 1 => BeamAction::End,
                    _ => BeamAction::Continue,
                }];
                Event::Chord(chord)
            })
            .collect()
    };
    let (sixteenth, eighth) = (NoteValue::Sixteenth, NoteValue::Eighth);

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(5, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    voice.events.extend(group(&[
        (Step::C, 5, sixteenth, true),
        (Step::D, 5, sixteenth, true),
        (Step::E, 5, sixteenth, true),
        (Step::F, 5, sixteenth, true),
    ]));
    voice.events.extend(group(&[
        (Step::G, 4, eighth, false),
        (Step::A, 4, eighth, false),
        (Step::B, 4, eighth, false),
        (Step::C, 5, eighth, false),
    ]));
    voice.events.extend(group(&[
        (Step::E, 5, eighth, true),
        (Step::F, 5, eighth, true),
        (Step::G, 4, eighth, false),
        (Step::A, 4, eighth, false),
    ]));
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Written beams over rests, a bar for each way of making room: the second beam
/// running over a rest and broken at one, a beam going out past a rest, a rest
/// moving out of a beam's way, a triplet and two voices.
fn beam_over_rests_score() -> Score {
    use BeamAction::{Begin, Continue, End, ForwardHook};
    let chord = |step: Step, octave: i8, value: NoteValue, beams: &[BeamAction]| {
        let mut chord = Chord::single(Pitch::new(step, 0, octave), Duration::new(value));
        chord.beams = beams.to_vec();
        Event::Chord(chord)
    };
    let rest = |value: NoteValue| Event::Rest(Rest::new(Duration::new(value)));
    let (sixteenth, eighth) = (NoteValue::Sixteenth, NoteValue::Eighth);
    let sixteenths = |step: Step, octave: i8, levels: [&[BeamAction]; 3]| {
        vec![
            chord(step, octave, sixteenth, levels[0]),
            rest(sixteenth),
            chord(step, octave, sixteenth, levels[1]),
            chord(step, octave, sixteenth, levels[2]),
        ]
    };

    let measure = |number: u32, voices: Vec<Vec<Event>>| {
        let mut measure = Measure::new(number);
        for (index, events) in voices.into_iter().enumerate() {
            let mut voice = Voice::new(index as u8 + 1);
            voice.events = events;
            measure.voices.push(voice);
        }
        measure
    };

    let mut through = sixteenths(
        Step::A,
        4,
        [&[Begin, Begin], &[Continue, Continue], &[End, End]],
    );
    through.extend(sixteenths(
        Step::E,
        5,
        [&[Begin, ForwardHook], &[Continue, Begin], &[End, End]],
    ));
    let out = |octave: i8| {
        vec![
            chord(Step::C, octave, eighth, &[Begin]),
            rest(eighth),
            chord(Step::D, octave, eighth, &[End]),
            rest(eighth),
        ]
    };
    let mut pushed = out(4);
    pushed.extend(out(6));
    let mut moved = out(3);
    moved.extend(out(7));

    let ratio = TupletRatio::new(3, 2);
    let triplet = |silent: usize| -> Vec<Event> {
        let duration = Duration::new(eighth).with_tuplet(ratio);
        let mut actions = [Begin, End].into_iter();
        (0..3)
            .map(|index| {
                let (start, stop) = (index == 0, index == 2);
                if index == silent {
                    let mut rest = Rest::new(duration);
                    (rest.tuplet_start, rest.tuplet_stop) = (start, stop);
                    Event::Rest(rest)
                } else {
                    let mut chord = Chord::single(Pitch::new(Step::G, 0, 4), duration);
                    chord.beams = actions.next().into_iter().collect();
                    (chord.tuplet_start, chord.tuplet_stop) = (start, stop);
                    Event::Chord(chord)
                }
            })
            .collect()
    };
    let mut tuplets = triplet(1);
    tuplets.extend(triplet(2));
    tuplets.extend(triplet(0));
    tuplets.push(rest(NoteValue::Quarter));

    let mut upper = out(5);
    upper.extend(out(5));
    let mut lower = out(4);
    lower.extend(out(4));

    let mut measures = vec![
        measure(1, vec![through]),
        measure(2, vec![pushed]),
        measure(3, vec![moved]),
        measure(4, vec![tuplets]),
        measure(5, vec![upper, lower]),
    ];
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(2, 4));
    measures[1].attributes.time = Some(TimeSignature::new(4, 4));
    measures[4].right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

#[test]
fn beam_over_rests_engraves_as_expected() {
    let font = font_or_skip!();
    check("beam_over_rests", &beam_over_rests_score(), &font);
}

/// A rest the source declares the length of, over measures it left empty.
///
/// An exporter that writes `multiple-rest` often does not write the rests it
/// covers, so there is no silence to detect — only a measure with nothing in
/// it, which on its own says nothing.
fn declared_rest_score() -> Score {
    let sounding = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::G, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };

    let mut measures: Vec<Measure> = (1..=6)
        .map(|number| match number {
            1 | 6 => sounding(number),
            // Empty, not silent.
            _ => Measure::new(number),
        })
        .collect();
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    measures[1].multiple_rest = Some(4);
    measures[5].right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// Stretches of silence between snatches of music, and the two things that
/// stop a stretch being gathered into one rest.
///
/// Measures 2-5 rest on the only staff there is and are written as one bar.
/// Measure 9 carries a direction over its rest, so it has to stand on its own
/// and it splits the silence around it; measure 13 changes key, which opens a
/// new bar rather than breaking one, since a run may begin with anything a
/// reader has to be shown. The last four are a first-time bar with a gathered
/// rest inside it, which its bracket has to run over.
fn tacet_score() -> Score {
    let silent = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };
    let sounding = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::G, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };

    let mut measures: Vec<Measure> = (1..=18)
        .map(|number| match number {
            1 | 6 | 15 | 18 => sounding(number),
            _ => silent(number),
        })
        .collect();
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    measures[8].voices[0].events[0] = Event::Rest(Rest {
        directions: vec![Direction {
            kind: DirectionKind::Words {
                text: "waiting".into(),
                italic: false,
                bold: false,
                size: None,
            },
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }],
        ..Rest::new(Duration::Measure)
    });
    measures[12].attributes.key = Some(Key::Fifths(2));
    // A bracket opening before a gathered rest and closing after it, so that
    // the ending has to run unbroken over the bar.
    measures[14].ending_start = Some(vec![1]);
    measures[17].ending_stop = Some(EndingStop::Hooked);
    measures[17].right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A song long enough to break across systems, with a word and a held syllable
/// running over the breaks.
///
/// One whole note to a measure, so the breaks fall where the width says and
/// nothing else competes for the room. The word is drawn out over seven
/// measures straddling the first break, and the syllable that follows is held
/// to the end of the piece — over a whole system that carries no words at all,
/// which is the case a line has to survive.
fn broken_song_score() -> Score {
    /// The measure the word starts on, chosen so that the first break falls
    /// inside it.
    const FIRST_SUNG_MEASURE: usize = 4;

    let syllables = [
        ("in", Syllabic::Begin, false),
        ("ter", Syllabic::Middle, false),
        ("mi", Syllabic::Middle, false),
        ("na", Syllabic::Middle, false),
        ("bly", Syllabic::Middle, false),
        ("long", Syllabic::Middle, false),
        ("word", Syllabic::End, false),
        ("held", Syllabic::Single, true),
    ];

    let mut measures = Vec::new();
    for number in 1..=26u32 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == 26 {
            measure.right_barline = Barline::Final;
        }
        let mut chord = match note(Step::G, 4, NoteValue::Whole) {
            Event::Chord(chord) => chord,
            Event::Rest(_) => unreachable!("a note is a chord"),
        };
        let sung = (number as usize).checked_sub(FIRST_SUNG_MEASURE);
        if let Some((text, syllabic, extend)) = sung.and_then(|index| syllables.get(index)) {
            chord.lyrics.push(Lyric {
                number: 1,
                text: (*text).into(),
                syllabic: *syllabic,
                extend: *extend,
                align: LyricAlign::Center,
            });
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        measures.push(measure);
    }

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A repeated section, opened and closed, ending where the next one begins.
///
/// Long enough to break across systems, so that a repeat split by the break
/// has to keep a barline on both sides of it.
fn repeat_score() -> Score {
    let mut measures = Vec::new();
    for number in 1..=24u32 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
            measure.left_barline = Some(Barline::RepeatStart);
        }
        // Where one section ends and the next begins, drawn as one barline,
        // with a first-time bar closing into it and a second-time bar leaving
        // the repeat behind.
        if number == 3 {
            measure.ending_start = Some(vec![1]);
        }
        if number == 4 {
            measure.right_barline = Barline::RepeatEnd;
            measure.ending_stop = Some(EndingStop::Hooked);
            // Played three times, and its count has an ending's bracket over
            // the same barline to stand clear of.
            measure.repeat_times = Some(3);
        }
        if number == 5 {
            measure.left_barline = Some(Barline::RepeatStart);
            measure.ending_start = Some(vec![2, 3]);
        }
        if number == 6 {
            measure.ending_stop = Some(EndingStop::Open);
        }
        // The same pairing, but with the system break falling between them,
        // under an ending that the break carries over with it.
        if number == 19 {
            measure.ending_start = Some(vec![1]);
        }
        if number == 19 {
            measure.right_barline = Barline::RepeatEnd;
            // The twice a repeat means anyway, which is not worth printing.
            measure.repeat_times = Some(2);
        }
        if number == 20 {
            measure.left_barline = Some(Barline::RepeatStart);
        }
        if number == 22 {
            measure.ending_stop = Some(EndingStop::Hooked);
        }
        if number == 24 {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::B, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A miniature full score: a bracketed family with barlines running through
/// it, a second family holding a sub-group inside its bracket, and a braced
/// keyboard belonging to neither.
fn grouped_score() -> Score {
    let named = |id: &str, name: &str, abbreviation: &str, clef: Clef| {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(clef);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(2, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::G, 4, NoteValue::Half));
        measure.voices.push(voice);
        Part {
            source_id: id.into(),
            name: Some(name.into()),
            abbreviation: Some(abbreviation.into()),
            staves: vec![Staff::new(vec![measure])],
            ..Part::default()
        }
    };

    let mut piano = named("P6", "Piano", "Pno.", Clef::TREBLE);
    piano.staves.push(piano.staves[0].clone());
    piano.staves[1].measures[0].attributes.clef = Some(Clef::BASS);

    Score {
        info: ScoreInfo::default(),
        parts: vec![
            named("P1", "Flute", "Fl.", Clef::TREBLE),
            named("P2", "Oboe", "Ob.", Clef::TREBLE),
            named("P3", "Violin I", "Vln. I", Clef::TREBLE),
            named("P4", "Violin II", "Vln. II", Clef::TREBLE),
            named("P5", "Violoncello", "Vc.", Clef::BASS),
            piano,
        ],
        groups: vec![
            PartGroup {
                first: 0,
                end: 2,
                symbol: GroupSymbol::Bracket,
                name: Some("Woodwinds".into()),
                abbreviation: Some("Ww.".into()),
                barline: true,
                ..PartGroup::default()
            },
            PartGroup {
                first: 2,
                end: 5,
                symbol: GroupSymbol::Bracket,
                name: Some("Strings".into()),
                abbreviation: Some("Str.".into()),
                ..PartGroup::default()
            },
            // The divided upper part of that family, which must not push the
            // part below it away from its own section. Its name is written
            // inside the family's, one nesting level in.
            PartGroup {
                first: 2,
                end: 4,
                symbol: GroupSymbol::Line,
                name: Some("Violins".into()),
                abbreviation: Some("Vlns.".into()),
                ..PartGroup::default()
            },
        ],
        ..Score::default()
    }
}

/// Two named groups over the identical run of parts, which an exporter does
/// write separately: a bracketed family and a barline-only group inside it.
///
/// Neither encloses the other by range, so the order the score declares them
/// in is what says which is the outer one. Without that the two share a
/// column and a vertical middle, and their names are written over each other.
fn twinned_group_score() -> Score {
    let named = |id: &str, name: &str, abbreviation: &str| {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(2, 4));
        measure.right_barline = Barline::Final;
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::G, 4, NoteValue::Half));
        measure.voices.push(voice);
        Part {
            source_id: id.into(),
            name: Some(name.into()),
            abbreviation: Some(abbreviation.into()),
            staves: vec![Staff::new(vec![measure])],
            ..Part::default()
        }
    };

    Score {
        info: ScoreInfo::default(),
        parts: vec![
            named("P1", "Violin I", "Vln. I"),
            named("P2", "Violin II", "Vln. II"),
        ],
        groups: vec![
            // Declared first, so it is the outer one.
            PartGroup {
                first: 0,
                end: 2,
                symbol: GroupSymbol::Bracket,
                name: Some("Strings".into()),
                abbreviation: Some("Str.".into()),
                ..PartGroup::default()
            },
            PartGroup {
                first: 0,
                end: 2,
                symbol: GroupSymbol::Line,
                name: Some("Divisi".into()),
                abbreviation: Some("Div.".into()),
                barline: true,
                ..PartGroup::default()
            },
        ],
        ..Score::default()
    }
}

/// A voice that enters partway through the measure, its hole held open by
/// rests that are not printed.
fn spacer_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    upper.events.push(note(Step::G, 5, NoteValue::Whole));
    measure.voices.push(upper);

    // Three eighths of silence, which no single note value can express, so the
    // hole is two spacers and lands an onset in the middle of the measure that
    // nothing is drawn at.
    let mut lower = Voice::new(2);
    lower
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter))));
    lower
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))));
    lower.events.push(note(Step::C, 4, NoteValue::Eighth));
    lower.events.push(note(Step::E, 4, NoteValue::Half));
    measure.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Marks above a stem-down passage and below a stem-up one, stacked where a
/// note carries more than one.
fn articulation_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    for (step, octave, marks) in [
        // On a line and in a space, above and below, singly and stacked.
        (Step::E, 5, &[Articulation::Staccato][..]),
        (
            Step::D,
            5,
            &[Articulation::Staccato, Articulation::Accent][..],
        ),
        (Step::E, 4, &[Articulation::Tenuto][..]),
        (
            Step::F,
            4,
            &[Articulation::Marcato, Articulation::Staccatissimo][..],
        ),
    ] {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.articulations = marks.to_vec();
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A run of key changes: fewer sharps, then none, then flats — which is every
/// shape a cancellation takes.
fn key_change_score() -> Score {
    let mut measures = Vec::new();
    for (number, fifths) in [4, 2, 0, -2].into_iter().enumerate() {
        let mut measure = Measure::new(number as u32 + 1);
        measure.attributes.key = Some(Key::Fifths(fifths));
        if number == 0 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(2, 4));
        }
        if number == 3 {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::B, 4, NoteValue::Half));
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A signature that names its own accidentals, then a traditional one after
/// it: the second has to cancel what the first marked and the circle of fifths
/// cannot say what that was.
fn custom_key_score() -> Score {
    let mut first = Measure::new(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::Custom(vec![
        (Step::B, Accidental::Flat),
        (Step::E, Accidental::Flat),
        (Step::F, Accidental::Sharp),
    ]));
    first.attributes.time = Some(TimeSignature::new(2, 4));
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Half));
    first.voices.push(voice);

    let mut second = Measure::new(2);
    second.attributes.key = Some(Key::Fifths(1));
    second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Half));
    second.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second])],
        ..Score::default()
    }
}

/// A 19/4 bar whose metre and key are in force but not drawn, then a 4/4 bar
/// that shows its metre, then a key change that is hidden too.
fn hidden_signatures_score() -> Score {
    let bar = |number| {
        let mut measure = Measure::new(number);
        measure.voices.push(Voice {
            number: 1,
            events: vec![Event::Rest(Rest::new(Duration::Measure))],
        });
        measure
    };
    let mut first = bar(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::Fifths(2));
    first.attributes.time = Some(TimeSignature::new(19, 4));
    first.attributes.key_hidden = true;
    first.attributes.time_hidden = true;

    let mut second = bar(2);
    second.attributes.time = Some(TimeSignature::new(4, 4));

    let mut third = bar(3);
    third.attributes.key = Some(Key::Fifths(-1));
    third.attributes.key_hidden = true;
    third.right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    }
}

/// Drums on a percussion staff: a stated line, and one left to the default.
///
/// The staff carries a percussion clef, but the display step and octave are
/// read as if it were a treble clef, so C5 is the third space whatever the
/// clef says. A note that states nothing goes on the middle line.
fn percussion_score() -> Score {
    let drum = |display, head| {
        let mut note = Note::placed(NotePlacement::Unpitched {
            display,
            sound: None,
        });
        note.head = head;
        Event::Chord(Chord {
            id: Default::default(),
            duration: Duration::new(NoteValue::Quarter),
            notes: vec![note],
            ..Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter))
        })
    };

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef {
        shape: ClefShape::Percussion,
        line: 3,
        octave_change: 0,
    });
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(drum(Some((Step::C, 5)), NoteheadShape::X));
    voice.events.push(drum(None, NoteheadShape::Normal));
    voice
        .events
        .push(drum(Some((Step::G, 4)), NoteheadShape::Diamond));
    voice
        .events
        .push(drum(Some((Step::E, 4)), NoteheadShape::Cross));
    measure.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// An additive metre, then no metre at all.
///
/// The first bar writes 3+2/8 and has to draw the plus; the second is *senza
/// misura*, which draws nothing and beams nothing by the beat.
fn metre_score() -> Score {
    let eighths = |count: usize| {
        let mut voice = Voice::new(1);
        for _ in 0..count {
            voice.events.push(note(Step::B, 4, NoteValue::Eighth));
        }
        voice
    };

    let mut first = Measure::new(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.time = Some(TimeSignature::grouped(vec![3, 2], 8));
    first.voices.push(eighths(5));

    let mut second = Measure::new(2);
    second.attributes.time = Some(TimeSignature::Free);
    second.right_barline = Barline::Final;
    second.voices.push(eighths(4));

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second])],
        ..Score::default()
    }
}

/// A phrase under one slur and a second slur running over the barline, which
/// is what forces the stub at a system edge to be right.
fn slur_score() -> Score {
    let mut first = Measure::new(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.time = Some(TimeSignature::new(4, 4));

    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    voice.events.push(note(Step::A, 4, NoteValue::Quarter));
    first.voices.push(voice);

    let mut second = Measure::new(2);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::G, 4, NoteValue::Half));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    second.voices.push(voice);

    // A phrase whose middle stands well above both of its ends, which the slur
    // has to arch over rather than cut through.
    let mut third = Measure::new(3);
    third.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    voice.events.push(note(Step::B, 5, NoteValue::Quarter));
    voice.events.push(note(Step::A, 5, NoteValue::Quarter));
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    third.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 2));
    span(&mut score, SpannerKind::Slur, (0, 0, 0, 3), (0, 1, 0, 0));
    span(&mut score, SpannerKind::Slur, (0, 2, 0, 0), (0, 2, 0, 3));
    score
}

/// Two voices meeting at a second, which forces the lower voice off the shared
/// column, and at a unison of equal heads, which they share as one notehead
/// carrying both stems.
fn colliding_voice_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    // An accidental on the chord the other voice steps away from stays on the
    // column's left, where the stepping voice's own accidentals also stand.
    let mut sharpened = Chord::single(Pitch::new(Step::E, 1, 5), Duration::new(NoteValue::Quarter));
    sharpened.notes[0].accidental = Some(Accidental::Sharp);
    upper.events.push(Event::Chord(sharpened));
    upper.events.push(note(Step::C, 5, NoteValue::Quarter));
    // Both voices tie across the last two beats: each one's curve belongs on
    // the outside of the staff, not between the voices.
    upper.events.push(note(Step::G, 5, NoteValue::Quarter));
    upper.events.push(note(Step::G, 5, NoteValue::Quarter));
    measure.voices.push(upper);

    let mut lower = Voice::new(2);
    lower.events.push(note(Step::D, 5, NoteValue::Quarter));
    lower.events.push(note(Step::C, 5, NoteValue::Quarter));
    lower.events.push(note(Step::C, 5, NoteValue::Quarter));
    lower.events.push(note(Step::C, 5, NoteValue::Quarter));
    measure.voices.push(lower);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Tie, (0, 0, 0, 2), (0, 0, 0, 3));
    span(&mut score, SpannerKind::Tie, (0, 0, 1, 2), (0, 0, 1, 3));
    score
}

/// Two voices whose notes cross: the stem-down voice is the higher, so it steps
/// to the left of the column, accidental and all, while the stem-up chord, which
/// also holds a note far above the other voice, keeps the column. The last beat
/// parts an unlike unison, where the stem-down voice steps right.
fn crossed_voice_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut upper = Voice::new(1);
    upper.events.push(note(Step::D, 5, NoteValue::Quarter));
    let mut reaching = Chord::single(Pitch::new(Step::A, 0, 4), Duration::new(NoteValue::Quarter));
    reaching.notes.push(Note::new(Pitch::new(Step::F, 0, 5)));
    upper.events.push(Event::Chord(reaching));
    upper.events.push(note(Step::C, 5, NoteValue::Half));
    measure.voices.push(upper);

    let mut lower = Voice::new(2);
    let mut sharpened = Chord::single(Pitch::new(Step::E, 1, 5), Duration::new(NoteValue::Quarter));
    sharpened.notes[0].accidental = Some(Accidental::Sharp);
    lower.events.push(Event::Chord(sharpened));
    lower.events.push(note(Step::B, 4, NoteValue::Quarter));
    lower.events.push(note(Step::C, 5, NoteValue::Quarter));
    lower.events.push(note(Step::C, 5, NoteValue::Quarter));
    measure.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// Renders the layout as stable text, one mark per line.
fn dump(layout: &Layout) -> String {
    let mut out = String::new();
    for (page_index, page) in layout.pages.iter().enumerate() {
        let _ = writeln!(
            out,
            "page {page_index} {:.1}x{:.1}mm staff_space={:.3}mm",
            page.size.width_mm, page.size.height_mm, page.staff_space_mm
        );
        for mark in page.marks.iter() {
            let _ = writeln!(out, "  {}", format_mark(mark));
        }
        for (system_index, system) in page.systems.iter().enumerate() {
            let _ = writeln!(
                out,
                "  system {system_index} left={:.3} right={:.3}",
                system.left, system.right
            );
            for mark in &system.marks {
                let _ = writeln!(out, "    {}", format_mark(mark));
            }
            for staff in &system.staves {
                let _ = writeln!(
                    out,
                    "    staff part={} index={} top={:.3}",
                    staff.part, staff.staff, staff.top
                );
                for mark in &staff.marks {
                    let _ = writeln!(out, "      {}", format_mark(mark));
                }
                for measure in &staff.measures {
                    let _ = writeln!(
                        out,
                        "      measure {} left={:.3} right={:.3}",
                        measure.number, measure.left, measure.right
                    );
                    for mark in &measure.marks {
                        let _ = writeln!(out, "        {}", format_mark(mark));
                    }
                }
            }
        }
    }
    out
}

fn format_mark(mark: &Mark) -> String {
    match &mark.kind {
        MarkKind::Glyph(glyph) => format!(
            "glyph {:?} {} x={:.3} y={:.3} scale={:.3}{}",
            glyph.role,
            glyph.glyph,
            glyph.position.x,
            glyph.position.y,
            glyph.scale,
            // Every existing golden was written before rotation existed, so a
            // zero turn stays silent and none of them need to change.
            if glyph.rotation == 0 {
                String::new()
            } else {
                format!(" rotation={}", glyph.rotation)
            }
        ),
        MarkKind::Line(line) => format!(
            "line {:?} x1={:.3} y1={:.3} x2={:.3} y2={:.3} w={:.3}",
            line.role, line.from.x, line.from.y, line.to.x, line.to.y, line.thickness
        ),
        MarkKind::Path(shape) => format!(
            "path {:?} {} {}",
            shape.role,
            shape
                .stroke
                .map_or_else(|| "fill".to_owned(), |width| format!("stroke={width:.3}")),
            shape
                .path
                .commands
                .iter()
                .map(|command| match command {
                    PathCommand::MoveTo(p) => format!("M{:.3},{:.3}", p.x, p.y),
                    PathCommand::LineTo(p) => format!("L{:.3},{:.3}", p.x, p.y),
                    PathCommand::QuadTo { control, to } =>
                        format!("Q{:.3},{:.3} {:.3},{:.3}", control.x, control.y, to.x, to.y),
                    PathCommand::CubicTo {
                        control1,
                        control2,
                        to,
                    } => format!(
                        "C{:.3},{:.3} {:.3},{:.3} {:.3},{:.3}",
                        control1.x, control1.y, control2.x, control2.y, to.x, to.y
                    ),
                    PathCommand::Close => "Z".to_owned(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        ),
        MarkKind::Text(text) => format!(
            "text {:?} {:?} x={:.3} y={:.3} size={:.3} align={:?}{}{}",
            text.role,
            text.content,
            text.position.x,
            text.position.y,
            text.size,
            text.align,
            if text.style.italic { " italic" } else { "" },
            if text.style.bold { " bold" } else { "" },
        ),
    }
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.txt"))
}

fn check(name: &str, score: &Score, font: &SmuflFont) {
    check_with(name, score, font, &options());
}

fn check_with(name: &str, score: &Score, font: &SmuflFont, options: &EngraveOptions) {
    let actual = dump(&engrave(score, font, &NominalText, options));
    let path = golden_path(name);

    if std::env::var_os("OTOFU_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &actual).expect("failed to write the expected output");
        return;
    }

    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}\nrerun with OTOFU_UPDATE_GOLDEN=1 to create it",
            path.display()
        )
    });
    // Comparing whole documents keeps the failure message useful; line numbers
    // alone would not say what moved.
    assert_eq!(
        normalise(&expected),
        normalise(&actual),
        "engraved layout for {name} changed; rerun with OTOFU_UPDATE_GOLDEN=1 if intended"
    );
}

/// Line endings differ between checkouts, and they are not what is under test.
fn normalise(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[test]
fn a_scale_engraves_as_expected() {
    let font = font_or_skip!();
    check("scale", &scale_score(), &font);
}

#[test]
fn accidentals_dots_and_rests_engrave_as_expected() {
    let font = font_or_skip!();
    check("mixed", &mixed_score(), &font);
}

#[test]
fn beams_engrave_as_expected() {
    let font = font_or_skip!();
    check("beams", &beamed_score(), &font);
}

#[test]
fn a_grand_staff_engraves_as_expected() {
    let font = font_or_skip!();
    check("grand_staff", &grand_staff_score(), &font);
}

#[test]
fn chords_with_seconds_engrave_as_expected() {
    let font = font_or_skip!();
    check("clusters", &cluster_score(), &font);
}

#[test]
fn tuplets_engrave_as_expected() {
    let font = font_or_skip!();
    check("tuplets", &tuplet_score(), &font);
}

/// Between the lines, the bracket and number would run into the rests.
#[test]
fn a_tuplet_bracket_stays_off_the_staff() {
    let font = font_or_skip!();
    for (placement, notes) in [
        (Placement::Above, false),
        (Placement::Below, false),
        (Placement::Above, true),
    ] {
        let mut score = tuplet_score();
        let voice = &mut score.parts[0].staves[0].measures[0].voices[0];
        for event in &mut voice.events {
            let Event::Chord(chord) = event else {
                unreachable!()
            };
            if chord.tuplet_start {
                chord.tuplet_style.placement = Some(placement);
                chord.tuplet_style.bracket = otofu_model::TupletBracket::Shown;
            }
            if !notes {
                let mut rest = Rest::new(chord.duration);
                rest.tuplet_start = chord.tuplet_start;
                rest.tuplet_stop = chord.tuplet_stop;
                rest.tuplet_style = chord.tuplet_style;
                *event = Event::Rest(rest);
            }
        }
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let system = &layout.pages[0].systems[0];
        let top = system.staves[0].top;
        let mut lines = 0;
        for mark in system
            .marks()
            .filter(|mark| mark.role() == MarkRole::Tuplet)
        {
            if let MarkKind::Line(line) = &mark.kind {
                lines += 1;
                for y in [line.from.y, line.to.y] {
                    assert!(y < top || y > top + 4.0, "{placement:?}: {}", y - top);
                }
            }
        }
        assert_eq!(lines, 8, "two brackets of two hooks and a broken line");
    }
}

/// The number belongs by its note, so the bracket goes outside it.
#[test]
fn a_tuplet_bracket_goes_past_finger_numbers() {
    let font = font_or_skip!();
    for above in [true, false] {
        let placement = if above {
            Placement::Above
        } else {
            Placement::Below
        };
        let mut score = tuplet_score();
        for event in &mut score.parts[0].staves[0].measures[0].voices[0].events {
            let Event::Chord(chord) = event else {
                unreachable!()
            };
            chord.notes[0].fingering = Some(Fingering {
                text: "2".to_owned(),
                placement: Some(placement),
            });
            chord.tuplet_style.placement = Some(placement);
            chord.tuplet_style.bracket = otofu_model::TupletBracket::Shown;
        }
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let system = &layout.pages[0].systems[0];
        let ys = |role: MarkRole| {
            system
                .marks()
                .filter(move |mark| mark.role() == role)
                .flat_map(|mark| match &mark.kind {
                    MarkKind::Line(line) => {
                        vec![(line.from.x, line.from.y), (line.to.x, line.to.y)]
                    }
                    MarkKind::Glyph(glyph) => vec![(glyph.position.x, glyph.position.y)],
                    _ => Vec::new(),
                })
        };
        // Each of the two tuplets is compared with its own three numbers.
        let digits: Vec<_> = ys(MarkRole::Fingering).collect();
        assert_eq!(digits.len(), 6);
        for (own, others) in [(&digits[..3], &digits[3..]), (&digits[3..], &digits[..3])] {
            let near = |x: f32, set: &[(f32, f32)]| {
                set.iter()
                    .map(|digit| (digit.0 - x).abs())
                    .fold(f32::MAX, f32::min)
            };
            for (x, y) in ys(MarkRole::Tuplet).filter(|at| near(at.0, own) < near(at.0, others)) {
                for digit in own {
                    assert!(
                        if above { y < digit.1 } else { y > digit.1 },
                        "{placement:?}: {y} at {x}, number at {digit:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn two_voices_engrave_as_expected() {
    let font = font_or_skip!();
    check("two_voices", &two_voice_score(), &font);
}

#[test]
fn directions_engrave_as_expected() {
    let font = font_or_skip!();
    check("directions", &direction_score(), &font);
}

#[test]
fn words_dashes_engrave_as_expected() {
    let font = font_or_skip!();
    check("words_dashes", &words_dashes_score(), &font);
}

#[test]
fn words_bracket_engraves_as_expected() {
    let font = font_or_skip!();
    check("words_bracket", &words_bracket_score(), &font);
}

#[test]
fn overlapping_directions_engrave_in_tiers() {
    let font = font_or_skip!();
    check("directions_in_tiers", &directions_in_tiers_score(), &font);
}

/// Four bars of a two-staff piano part. The first and third each beam four
/// eighths on the upper staff with the middle two shifted onto the lower one
/// — the beam stays on the upper staff's own measure (see
/// `move_shifted_marks`), but two of its stems are drawn on the lower staff,
/// squeezing the row a "pp" belonging to the lower staff (placed above it,
/// under the beam) is centred in right onto it. The third bar repeats the
/// shape mid-system, not at its opening, where the measure's content start
/// has no clef, key or time to make room for. The fourth repeats that same
/// squeeze with no leading rest at all, so the beam's own left edge sits
/// right at the bar's own content start: sliding its "pp" left as far as the
/// floor allows is not enough room to clear it, so it is the one bar in the
/// score where the horizontal dodge itself gives up and the vertical
/// fallback is what has to clear it (see `dodge_vertically`). The second bar
/// beams four eighths that never leave the upper staff, with its own "pp"
/// below it as a control: its gap holds nothing a direction there could run
/// into, so nothing should move it.
fn dynamic_dodges_a_cross_staff_beam_score() -> Score {
    let pitches = [(Step::C, 5), (Step::C, 3), (Step::D, 3), (Step::E, 5)];

    // A leading rest, so the beam's own leftmost stem lands to the right of
    // the bar's content start; the beamed group itself, with its middle two
    // chords shifted onto the lower staff; then enough rest to fill the bar.
    let crossing_upper_voice = || {
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
        for (index, &(step, octave)) in pitches.iter().enumerate() {
            let mut chord = Chord::single(
                Pitch::new(step, 0, octave),
                Duration::new(NoteValue::Eighth),
            );
            chord.beams = vec![match index {
                0 => BeamAction::Begin,
                3 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            if (1..3).contains(&index) {
                chord.staff_shift = 1;
            }
            voice.events.push(Event::Chord(chord));
        }
        voice.events.push(Event::Rest(Rest::new(Duration::dotted(
            NoteValue::Quarter,
            1,
        ))));
        voice
    };
    // Matches the upper voice's own leading rest, so this chord starts at the
    // same onset as the beam's own leader and is naturally drawn under it —
    // the squeeze `row_above` centres the row into. The direction's floor is
    // the *measure's* own content start regardless, well left of that onset,
    // which is the room the dodge has to clear the beam into.
    let crossing_lower_voice = || {
        let mut voice = Voice::new(1);
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
        let mut chord = Chord::single(
            Pitch::new(Step::C, 0, 2),
            Duration::dotted(NoteValue::Half, 1),
        );
        chord.directions = vec![Direction {
            kind: DirectionKind::Dynamic("pp".into()),
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }];
        voice.events.push(Event::Chord(chord));
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Eighth))));
        voice
    };
    // Same shape, but with no leading rest at all: the beam's own left edge
    // now sits right at the bar's own content start, leaving the dodge no
    // room to slide left into — the horizontal dodge has to give up, leaving
    // the vertical fallback to clear the beam instead. This is the squeeze
    // DebuMandSample's own bar 2 "pp" runs into: not an unusually wide
    // dynamic, an unusually narrow gap before the beam.
    let crossing_upper_voice_squeezed = || {
        let mut voice = Voice::new(1);
        for (index, &(step, octave)) in pitches.iter().enumerate() {
            let mut chord = Chord::single(
                Pitch::new(step, 0, octave),
                Duration::new(NoteValue::Eighth),
            );
            chord.beams = vec![match index {
                0 => BeamAction::Begin,
                3 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            if (1..3).contains(&index) {
                chord.staff_shift = 1;
            }
            voice.events.push(Event::Chord(chord));
        }
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        voice
    };
    let crossing_lower_voice_squeezed = || {
        let mut voice = Voice::new(1);
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 2), Duration::new(NoteValue::Half));
        chord.directions = vec![Direction {
            kind: DirectionKind::Dynamic("pp".into()),
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        }];
        voice.events.push(Event::Chord(chord));
        voice
            .events
            .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
        voice
    };

    let mut crossing = Measure::new(1);
    crossing.attributes.clef = Some(Clef::TREBLE);
    crossing.attributes.key = Some(Key::C_MAJOR);
    crossing.attributes.time = Some(TimeSignature::new(4, 4));
    crossing.voices.push(crossing_upper_voice());

    let mut plain = Measure::new(2);
    let mut voice = Voice::new(1);
    for (index, &(step, octave)) in pitches.iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave.max(4)),
            Duration::new(NoteValue::Eighth),
        );
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            3 => BeamAction::End,
            _ => BeamAction::Continue,
        }];
        if index == 0 {
            chord.directions = vec![Direction {
                kind: DirectionKind::Dynamic("pp".into()),
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }];
        }
        voice.events.push(Event::Chord(chord));
    }
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    plain.voices.push(voice);

    let mut crossing_mid = Measure::new(3);
    crossing_mid.voices.push(crossing_upper_voice());

    let mut crossing_squeezed = Measure::new(4);
    crossing_squeezed.right_barline = Barline::Final;
    crossing_squeezed
        .voices
        .push(crossing_upper_voice_squeezed());

    let mut lower_crossing = Measure::new(1);
    lower_crossing.attributes.clef = Some(Clef::BASS);
    lower_crossing.voices.push(crossing_lower_voice());

    let mut lower_plain = Measure::new(2);
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    lower_plain.voices.push(voice);

    let mut lower_crossing_mid = Measure::new(3);
    lower_crossing_mid.voices.push(crossing_lower_voice());

    let mut lower_crossing_squeezed = Measure::new(4);
    lower_crossing_squeezed.right_barline = Barline::Final;
    lower_crossing_squeezed
        .voices
        .push(crossing_lower_voice_squeezed());

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![
                Staff::new(vec![crossing, plain, crossing_mid, crossing_squeezed]),
                Staff::new(vec![
                    lower_crossing,
                    lower_plain,
                    lower_crossing_mid,
                    lower_crossing_squeezed,
                ]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn a_dynamic_dodges_a_cross_staff_beam() {
    let font = font_or_skip!();
    check(
        "dynamic_dodges_cross_staff_beam",
        &dynamic_dodges_a_cross_staff_beam_score(),
        &font,
    );
}

/// The dodge only ever moves a direction left of where it would otherwise
/// sit, clear of the beam, and never past its own bar's start; the control
/// dynamic in the second bar, whose gap holds no cross-staff beam, keeps its
/// exact original position.
#[test]
fn a_dynamic_dodged_off_a_cross_staff_beam_clears_it_and_the_control_does_not_move() {
    let font = font_or_skip!();
    let score = dynamic_dodges_a_cross_staff_beam_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let metrics = Metrics::new(&font, &NominalText);

    // Each "pp" is two `dynamicPiano` glyphs sharing one source; union them
    // into the one box the dodge logic itself tests against.
    let mut boxes: std::collections::HashMap<Source, Rect> = std::collections::HashMap::new();
    for mark in Layout::page_marks(&layout.pages[0]) {
        if mark.role() != MarkRole::Direction {
            continue;
        }
        let Some(source) = mark.source else { continue };
        let rect = bounds(mark, &metrics);
        boxes
            .entry(source)
            .and_modify(|acc| {
                *acc = Rect::new(
                    acc.left.min(rect.left),
                    acc.top.min(rect.top),
                    acc.right.max(rect.right),
                    acc.bottom.max(rect.bottom),
                )
            })
            .or_insert(rect);
    }
    assert_eq!(
        boxes.len(),
        4,
        "expected the three crossing bars' dynamics and the control"
    );

    let overlaps = |a: &Rect, b: &Rect| {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    };

    // One crossing bar's own "pp" no longer overlaps its beam.
    // `event` is 1 where a leading rest comes before the chord, 0 for the
    // fourth bar's own voice, which has none.
    let check_crossing_bar = |measure: usize, event: usize| {
        let beams: Vec<Rect> = system.staves[0].measures[measure]
            .marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Beam)
            .map(|mark| bounds(mark, &metrics))
            .collect();
        assert_eq!(beams.len(), 1, "expected one beam for the crossing group");
        let beam = beams[0];

        let crossing_chord = chord_at(&score, 1, measure, 0, event);
        let crossing_box = boxes[&Source::attached(crossing_chord.id, Attached::Direction, 0)];
        assert!(
            !overlaps(&crossing_box, &beam),
            "the dynamic over the crossing beam should no longer overlap it: \
             {crossing_box:?} vs {beam:?}"
        );
        crossing_box
    };
    // The first and third bars' own box's left edge also never crosses the
    // *measure's* own content start — the x of the column at onset zero,
    // which is exactly the content start here since a rest asks for no lead
    // of its own (`event_extent`). The fourth bar's box is not slid at all
    // (see below), so this does not apply to it: its natural, centred box
    // straddles its own content start, since the note it belongs to starts
    // right there.
    for measure in [0, 2] {
        let crossing_box = check_crossing_bar(measure, 1);
        let content_start = system.staves[1].measures[measure].columns[0].x;
        assert!(
            crossing_box.left >= content_start - 1e-4,
            "a dodge should never push a direction's box left of its own \
             measure's content start: {crossing_box:?} vs content start {content_start}"
        );
    }

    // The fourth bar has no leading rest, so its beam's own left edge sits
    // right at its own content start — no room for the horizontal dodge to
    // slide its "pp" into, so it is the one bar where the vertical fallback
    // is what has to clear the beam instead: its box still clears it
    // (`check_crossing_bar`'s own assertion), but does so without sliding —
    // its centre stays on its own notehead — and clears both staves' own ink
    // over its x-range too, not only the beam.
    let squeezed_box = check_crossing_bar(3, 0);
    let squeezed_chord = chord_at(&score, 1, 3, 0, 0);
    let squeezed_note = squeezed_chord.notes[0].id;
    let squeezed_notehead = system.staves[1].measures[3]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::Notehead
                    && mark.source.is_some_and(|source| source.id == squeezed_note) =>
            {
                Some(bounds(mark, &metrics))
            }
            _ => None,
        })
        .expect("squeezed chord's own notehead");
    let squeezed_middle = (squeezed_box.left + squeezed_box.right) * 0.5;
    let squeezed_notehead_middle = (squeezed_notehead.left + squeezed_notehead.right) * 0.5;
    assert!(
        (squeezed_middle - squeezed_notehead_middle).abs() < 0.3,
        "the vertical fallback moves a direction's baseline, not its x: \
         dynamic {squeezed_middle}, notehead {squeezed_notehead_middle}"
    );
    let ink_in_squeezed_bar: Vec<Rect> = system
        .staves
        .iter()
        .filter_map(|staff| staff.measures.get(3))
        .flat_map(|measure| &measure.marks)
        .filter(|mark| {
            matches!(
                mark.role(),
                MarkRole::Notehead
                    | MarkRole::Accidental
                    | MarkRole::AugmentationDot
                    | MarkRole::Stem
                    | MarkRole::Flag
                    | MarkRole::Beam
                    | MarkRole::LedgerLine
                    | MarkRole::Rest
            )
        })
        .map(|mark| bounds(mark, &metrics))
        .collect();
    for ink in &ink_in_squeezed_bar {
        assert!(
            !overlaps(&squeezed_box, ink),
            "the vertically dodged dynamic should clear every staff's own ink \
             in the gap, not only the beam: {squeezed_box:?} vs {ink:?}"
        );
    }

    let control_chord = chord_at(&score, 0, 1, 0, 0);
    let control_box = boxes[&Source::attached(control_chord.id, Attached::Direction, 0)];
    let control_note = control_chord.notes[0].id;
    let notehead = system.staves[0].measures[1]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::Notehead
                    && mark.source.is_some_and(|source| source.id == control_note) =>
            {
                Some(bounds(mark, &metrics))
            }
            _ => None,
        })
        .expect("control chord's own notehead");
    let control_middle = (control_box.left + control_box.right) * 0.5;
    let notehead_middle = (notehead.left + notehead.right) * 0.5;
    // A dynamic is centred on its note by advance width, not by the ink
    // bounds this test reads back, so the two centres are close but not
    // exact; any dodge shift is several staff spaces, far past this
    // tolerance, so a mismatch here can only mean the control actually moved.
    assert!(
        (control_middle - notehead_middle).abs() < 0.3,
        "the control dynamic, whose bar has no cross-staff beam, should stay \
         centred on its own notehead, unmoved: dynamic {control_middle}, notehead {notehead_middle}"
    );
}

/// A beam settles the direction for every chord under it, so the accidentals
/// of one that asked for the other direction are inset to clear the notehead
/// the beam's direction puts across the stem, not the one its own would have.
#[test]
fn a_beam_settles_where_an_overruled_chord_insets_its_accidentals() {
    let font = font_or_skip!();
    check("beamed_override", &beamed_override_score(), &font);
}

/// Two groups over the identical run of parts nest by the order the score
/// declares them in, since neither range encloses the other.
#[test]
fn twinned_groups_nest_by_the_order_they_are_written() {
    let font = font_or_skip!();
    check("twinned_groups", &twinned_group_score(), &font);
}

/// A hairpin is drawn where it opened, so its closing mark belongs on that
/// side too: reserving a row for a wedge nothing draws pushes what is really
/// written there away from the staff for nothing.
#[test]
fn a_hairpin_closing_on_the_other_side_reserves_no_row_there() {
    let font = font_or_skip!();
    check("crossed_hairpin", &crossed_hairpin_score(), &font);
}

/// A hairpin that opens and closes on one long note spans that note. An
/// import does this where the source placed both ends inside the note, by
/// offset: the wedge has nowhere else to hang, and a wedge of no length is
/// not drawn at all.
#[test]
fn a_hairpin_opening_and_closing_on_one_note_spans_it() {
    let font = font_or_skip!();

    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut chord = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Whole));
    chord.directions = vec![
        Direction {
            kind: DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Diminuendo,
            },
            placement: Some(Placement::Below),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
        Direction {
            kind: DirectionKind::HairpinStop { number: 1 },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
    ];
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(chord));
    measure.voices.push(voice);
    let score = Score {
        parts: vec![part(vec![measure])],
        ..Score::default()
    };

    let layout = engrave(&score, &font, &NominalText, &options());
    let page = &layout.pages[0];
    let wedge: Vec<(f32, f32)> = Layout::page_marks(page)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Hairpin => {
                Some((line.from.x.min(line.to.x), line.from.x.max(line.to.x)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(wedge.len(), 2, "a wedge is two lines, got {wedge:?}");
    let (left, right) = wedge[0];
    let system = &page.systems[0];
    let staff_right = system.staves[0]
        .measures
        .last()
        .map_or(f32::MAX, |m| m.right);
    assert!(
        right - left > 10.0,
        "the wedge should span most of the whole note's width, got {left}..{right}"
    );
    assert!(
        right <= staff_right,
        "the wedge should stop at the barline ({staff_right}), got {right}"
    );
}

/// Words written under a diminuendo stand beyond it rather than on it, on the
/// upper staff of a piano part, where the row below holds the gap to the staff
/// beneath.
#[test]
fn words_under_a_hairpin_stand_beyond_it() {
    let font = font_or_skip!();

    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for (step, directions) in [
        (
            Step::A,
            vec![
                Direction {
                    kind: DirectionKind::HairpinStart {
                        number: 1,
                        shape: Hairpin::Diminuendo,
                    },
                    placement: Some(Placement::Below),
                    source_height: None,
                    offset: Beats::from_integer(0),
                    shift: 0,
                    align: None,
                },
                Direction {
                    kind: DirectionKind::Words {
                        text: "espressivo".into(),
                        italic: true,
                        bold: false,
                        size: None,
                    },
                    placement: Some(Placement::Below),
                    source_height: None,
                    offset: Beats::new(1, 8),
                    shift: 0,
                    align: None,
                },
            ],
        ),
        (
            Step::G,
            vec![Direction {
                kind: DirectionKind::HairpinStop { number: 1 },
                placement: Some(Placement::Below),
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }],
        ),
    ] {
        let mut chord = Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Half));
        chord.directions = directions;
        voice.events.push(Event::Chord(chord));
    }
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(5);
    voice.events.push(note(Step::C, 3, NoteValue::Whole));
    lower.voices.push(voice);

    let score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            abbreviation: None,
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    check("words_beneath_a_hairpin", &score, &font);
}

/// Dynamics and words stand where the source put them along the bar: aligned
/// by their left edge, centre or right edge at a position moved sideways, and
/// written between two notes. A mark with no alignment stays centred on its
/// note's head.
#[test]
fn directions_stand_along_the_bar() {
    let font = font_or_skip!();
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let below =
        |kind: DirectionKind, offset: Beats, shift: i32, align: Option<DirectionAlign>| Direction {
            kind,
            placement: Some(Placement::Below),
            source_height: None,
            offset,
            shift,
            align,
        };
    let words = |text: &str| DirectionKind::Words {
        text: text.into(),
        italic: true,
        bold: false,
        size: None,
    };
    let nowhere = Beats::from_integer(0);
    let mut voice = Voice::new(1);
    for (step, directions) in [
        (
            Step::C,
            vec![below(
                DirectionKind::Dynamic("pp".into()),
                nowhere,
                -5,
                Some(DirectionAlign::Left),
            )],
        ),
        (
            Step::E,
            vec![below(
                DirectionKind::Dynamic("mf".into()),
                nowhere,
                7,
                Some(DirectionAlign::Center),
            )],
        ),
        (
            Step::G,
            vec![
                Direction {
                    placement: Some(Placement::Above),
                    ..below(words("poco"), Beats::new(-1, 32), 0, None)
                },
                below(DirectionKind::Dynamic("p".into()), nowhere, 0, None),
            ],
        ),
        (
            Step::E,
            vec![
                below(
                    DirectionKind::Dynamic("f".into()),
                    Beats::new(-1, 16),
                    0,
                    None,
                ),
                below(words("dim."), nowhere, 130, Some(DirectionAlign::Right)),
            ],
        ),
    ] {
        let mut chord = Chord::single(Pitch::new(step, 0, 5), Duration::new(NoteValue::Quarter));
        chord.directions = directions;
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);

    let score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    check("directions_along_the_bar", &score, &font);
}

/// A pedal above a staff hooks downwards, towards the music it holds. Hooking
/// it upwards points the bracket away from everything it is about.
#[test]
fn a_pedal_above_a_staff_hooks_towards_it() {
    let font = font_or_skip!();
    check("pedal_above", &pedal_above_score(), &font);
}

/// What a score looks like when it has just been started: one part of two
/// braced staves, resting.
///
/// Engraved without consolidation, which is what a new document is opened
/// with: every bar of it rests, so gathering them would show one long bar with
/// a count over it and no measures to put a note into.
#[test]
fn a_blank_score_engraves_as_expected() {
    let font = font_or_skip!();
    let mut options = options();
    options.rests.consolidate = false;
    check_with(
        "blank_score",
        &Score::blank(&Blank::default()),
        &font,
        &options,
    );
}

/// A measure holding nothing at all still stands for its metre's worth of
/// time. Spacing it by what it contains gives it none, so it would collapse to
/// a pair of barlines side by side — which is what an import leaves wherever a
/// source states a multi-measure rest.
#[test]
fn a_measure_holding_nothing_is_still_a_measure_wide() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: 5,
        ..Blank::default()
    });
    for measure in &mut score.parts[0].staves[0].measures {
        measure.voices.clear();
    }
    let layout = engrave(&score, &font, &NominalText, &options());
    let bars = &layout.pages[0].systems[0].staves[0].measures;
    // The first also carries the clef and the metre, so the later ones are
    // what says an empty bar is a bar wide.
    let width = bars[1].right - bars[1].left;
    assert!(width > 8.0, "an empty bar came out {width}mm wide");
    // The last one closes on the final barline, which is wider than a plain
    // one, so it is left out.
    for bar in &bars[2..bars.len() - 1] {
        assert!((bar.right - bar.left - width).abs() < 0.01);
    }
}

/// A score short enough to hold only one system is the whole of the page's
/// music: leaving it at its natural width would look unfinished rather than
/// short, so it is stretched even where `justify_last` is off.
#[test]
fn a_score_with_only_one_system_fills_the_line_by_default() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.justify_last = false;
    let score = narrow_measure_score(4);
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        layout.pages[0].systems.len(),
        1,
        "premise: the score fits in one system"
    );
    let right = layout.pages[0].systems[0].right;
    let expected = page_right_edge(&opts);
    assert!(
        (right - expected).abs() < 0.01,
        "the only system stopped at {right}, short of the line's {expected}"
    );
}

/// A final system holding a single bar out of many reads as a mistake if
/// stretched across the page, so it is left at its natural width.
#[test]
fn a_last_system_holding_one_short_bar_does_not_stretch() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.justify_last = false;
    // Pinned to factor 1: the premise below is calibrated against
    // uncompressed measure widths.
    opts.system.least_stretch = 1.0;
    // Calibrated against this crate's own measure widths (see
    // `measure_numbers.txt`): the first system holds 8 of these bars and
    // every later one 9, so 18 bars leave a single bar on a third system.
    let score = narrow_measure_score(18);
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems = &layout.pages[0].systems;
    assert_eq!(systems.len(), 3, "premise: three systems");
    let last = systems.last().unwrap();
    assert_eq!(
        last.staves[0].measures.len(),
        1,
        "premise: the last system holds one bar"
    );
    let expected = page_right_edge(&opts);
    assert!(
        last.right < expected - 1.0,
        "a lone short bar was stretched to {}, the line's full {expected}",
        last.right
    );
}

/// A final system already most of the way to full reads as engraved once
/// stretched the rest of the way, so it is justified like any other.
#[test]
fn a_last_system_above_the_fill_fraction_stretches() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.justify_last = false;
    // Pinned to factor 1: the premise below is calibrated against
    // uncompressed measure widths.
    opts.system.least_stretch = 1.0;
    // 8 bars on the first system, 9 on the second, leaving 7 of 9 — 78%,
    // above the 60% default — on the third.
    let score = narrow_measure_score(24);
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems = &layout.pages[0].systems;
    assert_eq!(systems.len(), 3, "premise: three systems");
    let last = systems.last().unwrap();
    assert_eq!(
        last.staves[0].measures.len(),
        7,
        "premise: the last system holds seven bars"
    );
    let expected = page_right_edge(&opts);
    assert!(
        (last.right - expected).abs() < 0.01,
        "a mostly full last system stopped at {}, short of the line's {expected}",
        last.right
    );
}

/// The 18-bar score of `a_last_system_holding_one_short_bar_does_not_stretch`
/// takes three systems (8, 9, 1) at factor 1; compressing lets the last
/// bar's system merge into the one before it instead of standing alone.
#[test]
fn least_stretch_lets_a_short_final_system_merge_into_the_one_before() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.justify_last = false;
    // The "factor 1" premise below needs pinning explicitly now that the
    // default itself compresses.
    opts.system.least_stretch = 1.0;
    let score = narrow_measure_score(18);

    let default_layout = engrave(&score, &font, &NominalText, &opts);
    let default_spans: Vec<usize> = default_layout.pages[0]
        .systems
        .iter()
        .map(|system| system.staves[0].measures.len())
        .collect();
    assert_eq!(
        default_spans,
        vec![8, 9, 1],
        "premise: three systems at factor 1"
    );

    opts.system.least_stretch = 0.9;
    let compressed_layout = engrave(&score, &font, &NominalText, &opts);
    let compressed_spans: Vec<usize> = compressed_layout.pages[0]
        .systems
        .iter()
        .map(|system| system.staves[0].measures.len())
        .collect();
    assert_eq!(
        compressed_spans,
        vec![9, 9],
        "least_stretch should let the score fit two systems instead of three"
    );

    let expected = page_right_edge(&opts);
    for system in &compressed_layout.pages[0].systems {
        assert!(
            system.right <= expected + 0.01,
            "no system should run past the line even once compressed, got {}",
            system.right
        );
    }
}

/// `SystemBreaks::Written` starts a system wherever the score marks one,
/// splitting the score's four bars into two systems of two rather than the
/// one system it would fill on its own.
#[test]
fn written_breaks_start_a_system_where_the_score_marks_one() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(4);
    score.parts[0].staves[0].measures[2].system_break = Some(Break::System);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems = &layout.pages[0].systems;
    assert_eq!(systems.len(), 2, "the mark should split the score in two");
    assert_eq!(systems[0].staves[0].measures.len(), 2);
    assert_eq!(systems[1].staves[0].measures.len(), 2);
    let expected = page_right_edge(&opts);
    for (index, system) in systems.iter().enumerate() {
        assert!(
            (system.right - expected).abs() < 0.01,
            "system {index} stopped at {}, short of the line's {expected}",
            system.right
        );
    }
}

/// A marked system too wide for the line — bar 19 of 24 is where the score
/// marks the next one, but only 8 or 9 of these narrow bars fit a line —
/// still breaks early inside it, and no system this yields runs past the
/// line.
#[test]
fn a_source_system_too_wide_for_the_line_still_breaks_inside_it() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(24);
    score.parts[0].staves[0].measures[18].system_break = Some(Break::System);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    opts.system.justify_last = false;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems = &layout.pages[0].systems;
    assert!(
        systems.len() > 2,
        "the 18-bar source system should not fit one line, found {} systems",
        systems.len()
    );
    assert!(
        systems
            .iter()
            .any(|system| system.staves[0].measures[0].number == 19),
        "a system should still open on the source's own break"
    );
    let expected = page_right_edge(&opts);
    for (index, system) in systems.iter().enumerate() {
        assert!(
            system.right <= expected + 0.01,
            "system {index} ran to {}, past the line's {expected}",
            system.right
        );
    }
}

/// Under `SystemBreaks::Own` a mark in the score changes nothing.
#[test]
fn own_breaks_ignore_a_source_mark() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(4);
    score.parts[0].staves[0].measures[2].system_break = Some(Break::System);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Own;
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        layout.pages[0].systems.len(),
        1,
        "the mark should have no effect under `Own`"
    );
}

/// The numbers of the measures each system of each page draws on its first
/// staff.
fn measure_numbers_by_page(layout: &Layout) -> Vec<Vec<Vec<u32>>> {
    layout
        .pages
        .iter()
        .map(|page| {
            page.systems
                .iter()
                .map(|system| {
                    system.staves[0]
                        .measures
                        .iter()
                        .map(|measure| measure.number)
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// The bars of each system of `score`, its marks followed, at the full staff
/// size.
fn full_size_lines(font: &SmuflFont, score: &Score) -> Vec<Vec<u32>> {
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(score, font, &NominalText, &opts);
    assert!(
        layout
            .pages
            .iter()
            .all(|page| page.staff_space_mm == opts.staff.space_mm),
        "premise: the score is not shrunk"
    );
    measure_numbers_by_page(&layout).concat()
}

/// `narrow_measure_score` with a system break on bar `number`.
fn broken_narrow_score(count: u32, number: u32) -> Score {
    let mut score = narrow_measure_score(count);
    score.parts[0].staves[0].measures[number as usize - 1].system_break = Some(Break::System);
    score
}

#[test]
fn an_unbroken_score_keeps_a_lone_last_bar() {
    let font = font_or_skip!();
    let lines = full_size_lines(&font, &narrow_measure_score(40));
    let count = (lines[0].len() + lines[1].len()) as u32 + 1;
    assert_eq!(
        full_size_lines(&font, &narrow_measure_score(count)),
        vec![lines[0].clone(), lines[1].clone(), vec![count]]
    );
}

#[test]
fn a_break_where_a_line_starts_changes_no_line() {
    let font = font_or_skip!();
    let unbroken = full_size_lines(&font, &narrow_measure_score(40));
    assert!(unbroken.len() > 2, "premise: several lines: {unbroken:?}");
    for line in &unbroken[1..] {
        assert_eq!(
            full_size_lines(&font, &broken_narrow_score(40, line[0])),
            unbroken,
            "break on bar {}",
            line[0]
        );
    }
}

#[test]
fn a_break_one_bar_early_changes_no_line_before_the_one_it_cuts() {
    let font = font_or_skip!();
    let unbroken = full_size_lines(&font, &narrow_measure_score(40));
    for (cut, pair) in unbroken.windows(2).enumerate() {
        let number = pair[1][0] - 1;
        let lines = full_size_lines(&font, &broken_narrow_score(40, number));
        assert_eq!(lines[..cut], unbroken[..cut], "break on bar {number}");
        assert_eq!(
            lines[cut],
            unbroken[cut][..unbroken[cut].len() - 1],
            "break on bar {number}"
        );
        assert_eq!(lines[cut + 1][0], number);
    }
}

#[test]
fn a_one_bar_line_before_a_break_is_evened_out_with_the_line_above() {
    let font = font_or_skip!();
    let unbroken = full_size_lines(&font, &narrow_measure_score(40));
    let number = unbroken[2][1];
    let lines = full_size_lines(&font, &broken_narrow_score(40, number));
    assert_eq!(lines[0], unbroken[0]);
    assert_eq!(
        [lines[1].clone(), lines[2].clone()].concat(),
        [&unbroken[1][..], &unbroken[2][..1]].concat()
    );
    assert!(
        lines[1].len() - lines[2].len() <= 1,
        "the two should be even, the upper the longer: {lines:?}"
    );
    assert_eq!(lines[3][0], number);
}

#[test]
fn a_short_last_line_of_the_score_after_a_break_is_left_short() {
    let font = font_or_skip!();
    let unbroken = full_size_lines(&font, &narrow_measure_score(40));
    let full = unbroken[1].len() as u32;
    // Two bars, the break, then one bar more than a line holds.
    let count = 2 + full + 1;
    assert_eq!(
        full_size_lines(&font, &broken_narrow_score(count, 3)),
        vec![vec![1, 2], (3..count).collect(), vec![count]]
    );
}

/// A page break starts a page, not only a system: bar 4 opens page 2
/// although all six bars would otherwise share one page.
#[test]
fn a_source_page_break_starts_a_new_page() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(6);
    score.parts[0].staves[0].measures[3].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        measure_numbers_by_page(&layout),
        vec![vec![vec![1, 2, 3]], vec![vec![4, 5, 6]]]
    );
}

/// A page break outranks neither the other breaks nor the packing: system
/// breaks before it still hold, and a page the break closes early stays short
/// rather than taking the system after it.
#[test]
fn a_source_page_break_follows_system_breaks_before_it() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(6);
    score.parts[0].staves[0].measures[2].system_break = Some(Break::System);
    score.parts[0].staves[0].measures[4].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        measure_numbers_by_page(&layout),
        vec![vec![vec![1, 2], vec![3, 4]], vec![vec![5, 6]]]
    );
}

/// `Own` ignores page breaks along with system breaks.
#[test]
fn own_breaks_ignore_a_source_page_break() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(6);
    score.parts[0].staves[0].measures[3].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Own;
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(layout.pages.len(), 1);
    assert_eq!(layout.pages[0].systems.len(), 1);
}

/// A page break shortens a page under a systems-per-page limit instead of
/// merging pages: with at most two systems a page, a break after the first
/// system leaves page 1 with one.
#[test]
fn a_source_page_break_shortens_a_page_under_a_systems_per_page_limit() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(6);
    for measure in score.parts[0].staves[0].measures.iter_mut().skip(1) {
        measure.system_break = Some(Break::System);
    }
    score.parts[0].staves[0].measures[1].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    opts.system.per_page = SystemsPerPage::AtMost(2);
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        measure_numbers_by_page(&layout),
        vec![
            vec![vec![1]],
            vec![vec![2], vec![3]],
            vec![vec![4], vec![5]],
            vec![vec![6]],
        ]
    );
}

/// A page break in a score of many pages holds wherever the packing and the
/// shrinking land: the bar after it still opens a page, and no bar is lost.
#[test]
fn a_source_page_break_holds_in_a_score_of_many_pages() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(60);
    for measure in score.parts[0].staves[0].measures.iter_mut().skip(1) {
        measure.system_break = Some(Break::System);
    }
    score.parts[0].staves[0].measures[30].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let pages = measure_numbers_by_page(&layout);
    assert!(pages.len() >= 3, "{pages:?}");
    assert!(
        pages.iter().any(|page| page[0] == vec![31]),
        "bar 31 should open a page: {pages:?}"
    );
    assert_eq!(
        pages
            .iter()
            .flatten()
            .flatten()
            .copied()
            .collect::<Vec<_>>(),
        (1..=60).collect::<Vec<_>>()
    );
}

/// The page count and staff size of `bars` one-bar systems with page breaks
/// before the bars numbered in `page_breaks`.
fn pages_and_staff_size(
    font: &SmuflFont,
    bars: u32,
    page_breaks: &[u32],
    source_pages: Option<u16>,
) -> (usize, f32) {
    let mut score = narrow_measure_score(bars);
    for measure in score.parts[0].staves[0].measures.iter_mut().skip(1) {
        let page = page_breaks.contains(&measure.number);
        measure.system_break = Some(if page { Break::Page } else { Break::System });
    }
    let mut opts = options();
    opts.page.source_pages = source_pages;
    let layout = engrave(&score, font, &NominalText, &opts);
    (layout.pages.len(), layout.pages[0].staff_space_mm)
}

#[test]
fn a_page_break_does_not_make_the_music_smaller() {
    let font = font_or_skip!();
    let full = options().staff.space_mm;
    let (pages, size) = pages_and_staff_size(&font, 60, &[], None);
    assert!(
        pages > 3 && size == full,
        "premise: {pages} pages at {size}"
    );
    let (broken, size) = pages_and_staff_size(&font, 60, &[30], None);
    assert!(broken >= pages, "{broken} pages, {pages} without the break");
    assert_eq!(size, full);
}

#[test]
fn the_sources_page_count_yields_to_the_users_page_breaks() {
    let font = font_or_skip!();
    let full = options().staff.space_mm;
    // Two bars more than two pages hold.
    let per_page = (2..)
        .find(|&bars| pages_and_staff_size(&font, bars, &[], None).0 == 2)
        .expect("a page fills up")
        - 1;
    let bars = 2 * per_page + 2;
    let second = per_page + 1;
    let third = 2 * per_page + 1;

    let (pages, size) = pages_and_staff_size(&font, bars, &[second], Some(2));
    assert!(pages == 2 && size < full, "kept: {pages} at {size}");
    // One break more asks for a page more, and none left for no count at all.
    for breaks in [&[second, third][..], &[]] {
        let (pages, size) = pages_and_staff_size(&font, bars, breaks, Some(2));
        assert_eq!((pages, size), (3, full), "breaks before {breaks:?}");
    }
    // A break taken off lowers nothing: three pages are still enough.
    assert_eq!(
        pages_and_staff_size(&font, bars, &[second], Some(3)),
        (3, full)
    );
}

/// A multi-measure rest stops at a page break: two rests of four bars
/// on two pages, rather than one of eight or two on one page.
#[test]
fn a_source_page_break_ends_a_multi_measure_rest_and_starts_a_page() {
    let font = font_or_skip!();
    let mut score = silent_score(&[]);
    score.parts[0].staves[0].measures[4].system_break = Some(Break::Page);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        measure_numbers_by_page(&layout),
        vec![vec![vec![1]], vec![vec![5]]]
    );
}

/// A break marked only on a staff a system leaves out under
/// `HideEmptyStaves::AsSource` still applies: forced breaks are read from the
/// whole score before any staff is hidden.
#[test]
fn a_break_on_a_staff_hidden_in_its_system_still_breaks() {
    let font = font_or_skip!();
    let mut score = hide_empty_score(Some(24));
    // Part 2 (index 1) rests throughout and is marked hidden everywhere, so
    // every system leaves its staff out — the mark still has to reach the
    // measure it names.
    score.parts[1].staves[0].measures[4].system_break = Some(Break::System);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let opens_on_bar_5 = layout.pages.iter().any(|page| {
        page.systems.iter().any(|system| {
            system
                .staves
                .first()
                .and_then(|staff| staff.measures.first())
                .is_some_and(|measure| measure.number == 5)
        })
    });
    assert!(
        opens_on_bar_5,
        "a system should open on bar 5 despite the mark sitting on a hidden staff"
    );
}

/// The default is one stretch for the whole system: unrelated to the measures
/// it holds, so setting it explicitly changes nothing.
#[test]
fn the_default_measure_width_mode_leaves_widths_unchanged() {
    let font = font_or_skip!();
    let opts = options();
    let score = mixed_content_score();
    let default_layout = engrave(&score, &font, &NominalText, &opts);

    let mut explicit = opts;
    explicit.system.measure_widths = MeasureWidthMode::Proportional;
    let explicit_layout = engrave(&score, &font, &NominalText, &explicit);

    assert_eq!(default_layout, explicit_layout);
}

/// Under `Equal`, measures of very different content in one justified system
/// come out the same width, unlike the default's one stretch for the system.
#[test]
fn equal_mode_gives_very_different_measures_the_same_width() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.measure_widths = MeasureWidthMode::Equal;
    let score = mixed_content_score();
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(layout.pages[0].systems.len(), 1, "premise: one system");

    let measures = &layout.pages[0].systems[0].staves[0].measures;
    let widths: Vec<f32> = measures.iter().map(|m| m.right - m.left).collect();
    for pair in widths.windows(2) {
        assert!(
            (pair[0] - pair[1]).abs() < 0.01,
            "measures of very different content should be equally wide, got {widths:?}"
        );
    }
}

/// A bar too busy for an equal share keeps its natural width, and the rest of
/// the system's width is shared equally among what is left.
#[test]
fn a_crowded_measure_keeps_its_natural_width_and_the_rest_split_evenly() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.measure_widths = MeasureWidthMode::Equal;
    let score = crowded_mixed_content_score();
    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(layout.pages[0].systems.len(), 1, "premise: one system");

    let system = &layout.pages[0].systems[0];
    let measures = &system.staves[0].measures;
    let busy_width = measures[0].right - measures[0].left;
    let sparse_widths = (
        measures[1].right - measures[1].left,
        measures[2].right - measures[2].left,
    );

    let natural_busy = natural_width_of(&lone_crowded_measure_score(), &font);
    assert!(
        natural_busy > (system.right - system.left) / 3.0,
        "premise: the busy bar needs more than an equal third"
    );
    assert!(
        (busy_width - natural_busy).abs() < 0.05,
        "a crowded bar should keep its natural width {natural_busy}, got {busy_width}"
    );
    assert!(
        (sparse_widths.0 - sparse_widths.1).abs() < 0.01,
        "the rest should split what is left equally, got {sparse_widths:?}"
    );
}

#[test]
fn measure_numbers_engrave_as_expected() {
    let font = font_or_skip!();
    check("measure_numbers", &many_measure_score(), &font);
}

#[test]
fn a_measure_number_moves_left_of_a_chord_name() {
    let font = font_or_skip!();
    let mut score = many_measure_score();
    for (index, measure) in score.parts[0].staves[0].measures.iter_mut().enumerate() {
        measure.number = index as u32 + 101;
        let event = &mut measure.voices[0].events[0];
        let Event::Chord(chord) = event else { continue };
        chord.directions.push(Direction {
            kind: DirectionKind::Harmony(Harmony::parse("Dm7").expect("a chord name")),
            placement: None,
            source_height: None,
            shift: 0,
            offset: Beats::default(),
            align: None,
        });
    }
    let layout = engrave(&score, &font, &NominalText, &options());
    let metrics = Metrics::new(&font, &NominalText);
    let mut seen = 0;
    for system in layout.pages.iter().flat_map(|page| &page.systems) {
        let of = |role: MarkRole| -> Vec<Rect> {
            let marks = system.marks().filter(|mark| mark.role() == role);
            marks.map(|mark| bounds(mark, &metrics)).collect()
        };
        let name = of(MarkRole::ChordSymbol)
            .into_iter()
            .map(|ink| ink.left)
            .fold(f32::MAX, f32::min);
        for number in of(MarkRole::MeasureNumber) {
            seen += 1;
            assert!(number.left >= system.left - 0.01);
            assert!(
                name - number.right >= 1.4,
                "{} before the name",
                name - number.right
            );
        }
    }
    assert!(seen > 0, "premise: a numbered system");
}

#[test]
fn a_measure_number_rises_only_over_music_that_reaches_it() {
    let font = font_or_skip!();
    let mut score = many_measure_score();
    let high = 6;
    score.parts[0].staves[0].measures[high - 1].voices[0].events =
        vec![note(Step::E, 6, NoteValue::Whole)];
    let mut options = options();
    options.measure_numbers.show = MeasureNumbers::Every(1);
    // Wide enough to reach the note after the barline.
    options.measure_numbers.size = 3.0;
    let layout = engrave(&score, &font, &NominalText, &options);
    let metrics = Metrics::new(&font, &NominalText);

    let usual = -options.measure_numbers.gap;
    let mut raised = Vec::new();
    for system in layout.pages.iter().flat_map(|page| &page.systems) {
        let heads: Vec<Rect> = system
            .marks()
            .filter(|mark| mark.role() == MarkRole::Notehead)
            .map(|mark| bounds(mark, &metrics))
            .collect();
        for mark in system.marks() {
            let MarkKind::Text(text) = &mark.kind else {
                continue;
            };
            if text.role != MarkRole::MeasureNumber {
                continue;
            }
            let number = Rect {
                bottom: text.position.y,
                ..bounds(mark, &metrics)
            };
            assert!(
                !heads.iter().any(|head| head.left < number.right
                    && head.right > number.left
                    && head.top < number.bottom
                    && head.bottom > number.top),
                "the number {} stands on a note",
                text.content
            );
            if (text.position.y - system.staves[0].top - usual).abs() > 0.01 {
                raised.push(text.content.clone());
            }
        }
    }
    assert_eq!(raised, [high.to_string()]);
}

#[test]
fn lyrics_engrave_as_expected() {
    let font = font_or_skip!();
    check("lyrics", &song_score(), &font);
}

#[test]
fn lyric_spanners_engrave_as_expected() {
    let font = font_or_skip!();
    check("lyric_spanners", &broken_song_score(), &font);
}

/// The third verse would otherwise land on ledger-line ink reaching up out of
/// the staff below; see `verse_over_high_ledgered_notes_score`.
#[test]
fn a_verse_block_clears_notes_reaching_up_from_the_staff_below() {
    let font = font_or_skip!();
    check(
        "verse_clears_staff_below",
        &verse_over_high_ledgered_notes_score(),
        &font,
    );
}

/// The other house's answer to the same break: the line carrying the rest of
/// the word opens with a hyphen of its own.
#[test]
fn a_broken_word_is_hyphenated_at_both_ends_where_the_settings_ask() {
    let font = font_or_skip!();
    // Pinned to factor 1: the fixture needs the word split across exactly
    // the system break that natural-width breaking gives it.
    let natural_stretch = |mut opts: EngraveOptions| -> EngraveOptions {
        opts.system.least_stretch = 1.0;
        opts
    };
    let defaults = natural_stretch(options());
    let both = natural_stretch(EngraveOptions {
        lyrics: LyricStyle {
            broken_word: BrokenWordHyphen::BothEnds,
            ..defaults.lyrics.clone()
        },
        ..options()
    });
    let words = |options: &EngraveOptions, system: usize| -> Vec<String> {
        engrave(&broken_song_score(), &font, &NominalText, options)
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .nth(system)
            .expect("the fixture must reach this system")
            .marks()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Lyric => Some(text.content.clone()),
                _ => None,
            })
            .collect()
    };
    // The system that holds the first half is untouched: it hyphenates either
    // way, and the setting only reaches the line that carries the rest.
    assert_eq!(words(&both, 0), words(&defaults, 0));
    assert_eq!(
        words(&defaults, 1).first().map(String::as_str),
        Some("long")
    );
    assert_eq!(
        words(&both, 1).iter().take(2).cloned().collect::<Vec<_>>(),
        ["-".to_string(), "long".to_string()]
    );
}

/// A held syllable's line stops under the last note it is held over, not at the
/// edge of the system: the barline at the end of the piece, or a rest.
#[test]
fn a_held_line_stops_at_the_end_of_its_melisma() {
    let font = font_or_skip!();
    let lyric_lines = |layout: &Layout| -> Vec<(f32, f32)> {
        layout
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.marks())
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Lyric => {
                    Some((line.from.x, line.to.x))
                }
                _ => None,
            })
            .collect()
    };

    // Held on the last note of the piece, over nothing after it: no line, where
    // one used to run on to the final barline.
    let mut score = song_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    assert_eq!(lyric_lines(&layout), []);

    // Held over the two notes after it, then a rest: the line ends with the
    // last of them, short of the rest and the barline.
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut held = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    held.lyrics.push(Lyric {
        number: 1,
        text: "Ah".into(),
        syllabic: Syllabic::Single,
        extend: true,
        align: LyricAlign::Center,
    });
    voice.events.push(Event::Chord(held));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    score.assign_ids();
    let last = chord_at(&score, 0, 0, 0, 2).notes[0].id;
    let layout = engrave(&score, &font, &NominalText, &options());
    let metrics = Metrics::new(&font, &NominalText);
    let head = layout.pages[0].systems[0].staves[0].measures[0]
        .marks
        .iter()
        .find(|mark| {
            mark.role() == MarkRole::Notehead && mark.source.is_some_and(|source| source.id == last)
        })
        .map(|mark| bounds(mark, &metrics))
        .expect("the last note of the melisma is drawn");
    let lines = lyric_lines(&layout);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        (lines[0].1 - head.right).abs() < 0.01,
        "the line ends at {}, the last note's head at {}",
        lines[0].1,
        head.right
    );
}

/// A line much shorter than a letter reads as a full stop.
#[test]
fn a_held_line_too_short_to_read_is_left_out() {
    let font = font_or_skip!();
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(1, 4));
    let mut voice = Voice::new(1);
    let sixteenth = Duration::new(NoteValue::Sixteenth);
    let mut held = Chord::single(Pitch::new(Step::C, 0, 5), sixteenth);
    held.lyrics.push(Lyric {
        number: 1,
        text: "lala".into(),
        syllabic: Syllabic::Single,
        extend: true,
        align: LyricAlign::Center,
    });
    voice.events.push(Event::Chord(held));
    voice.events.push(note(Step::D, 5, NoteValue::Sixteenth));
    let rest = Rest::new(Duration::new(NoteValue::Eighth));
    voice.events.push(Event::Rest(rest));
    measure.voices.push(voice);
    // Enough bars to fill the line, so that the notes are not spread.
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure; 12])],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let lengths: Vec<f32> = layout.pages[0].systems[0]
        .marks()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Lyric => Some(line.to.x - line.from.x),
            _ => None,
        })
        .collect();
    assert!(lengths.iter().all(|&length| length >= 1.0), "{lengths:?}");
}

/// The golden pins where the spanners land; this pins what they mean, since a
/// break moving one measure would otherwise quietly change which case is under
/// test.
#[test]
fn lyric_spanners_carry_over_a_system_break() {
    let font = font_or_skip!();
    // Pinned to factor 1: the fixture's case depends on exactly where the
    // natural-width break falls.
    let mut opts = options();
    opts.system.least_stretch = 1.0;
    let layout = engrave(&broken_song_score(), &font, &NominalText, &opts);
    let systems: Vec<&_> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .collect();
    assert!(systems.len() >= 3, "the fixture must break at least twice");

    let words = |index: usize| -> Vec<&str> {
        systems[index]
            .marks()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::Lyric => Some(text.content.as_str()),
                _ => None,
            })
            .collect()
    };
    let lines = |index: usize| -> Vec<(f32, f32)> {
        systems[index]
            .marks()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Lyric => {
                    Some((line.from.x, line.to.x))
                }
                _ => None,
            })
            .collect()
    };

    // A word split by the break is hyphenated where its first half ends, and
    // the next system opens with the syllable rather than with a second hyphen.
    let first = words(0);
    assert_eq!(
        first.last(),
        Some(&"-"),
        "no hyphen closed the first system"
    );
    assert_eq!(words(1).first(), Some(&"long"));

    // The held syllable's line reaches the edge, then opens the system after it
    // past the clef the system reprints — and survives a system sung on at all.
    let held = *lines(1).last().expect("the held syllable drew no line");
    assert_eq!(held.1, systems[1].right);
    assert!(words(2).is_empty(), "the last system should carry no words");
    let carried = lines(2);
    assert_eq!(carried.len(), 1, "the held line did not reopen alone");
    assert!(
        carried[0].0 > systems[2].left,
        "the carried line starts at {}, on the clef at {}",
        carried[0].0,
        systems[2].left
    );
    assert_eq!(carried[0].1, systems[2].right);
}

#[test]
fn multi_measure_rests_engrave_as_expected() {
    let font = font_or_skip!();
    check("multi_measure_rests", &tacet_score(), &font);
}

/// The golden pins the geometry; this pins which measures were gathered, which
/// is what a change to the rule would break first.
#[test]
fn silence_is_gathered_only_where_nothing_has_to_be_shown() {
    let font = font_or_skip!();
    let score = tacet_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let numbers: Vec<u32> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.staves.iter())
        .flat_map(|staff| staff.measures.iter())
        .map(|measure| measure.number)
        .collect();

    // 2-5 and 9-12 are gathered, the latter carrying its direction at the
    // start; 13 opens a bar of its own rather than joining the one before it,
    // and 16-17 are gathered inside the ending that opens on 15.
    assert_eq!(numbers, vec![1, 2, 6, 7, 9, 13, 15, 16, 18]);
    assert_eq!(score.measure_count(), 18);

    // Turning it off leaves every measure standing on its own.
    let mut plain = options();
    plain.rests.consolidate = false;
    let separate = engrave(&score, &font, &NominalText, &plain);
    let count: usize = separate
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.staves.iter())
        .map(|staff| staff.measures.len())
        .sum();
    assert_eq!(count, 18);
}

/// Eight silent measures, each with the directions given for its index.
fn silent_score(directions: &[(usize, DirectionKind)]) -> Score {
    let mut measures: Vec<Measure> = (1..=8)
        .map(|number| {
            let mut measure = Measure::new(number);
            let mut voice = Voice::new(1);
            voice.events.push(Event::Rest(Rest {
                directions: directions
                    .iter()
                    .filter(|(index, _)| *index + 1 == number as usize)
                    .map(|(_, kind)| Direction {
                        kind: kind.clone(),
                        placement: None,
                        source_height: None,
                        offset: Beats::from_integer(0),
                        shift: 0,
                        align: None,
                    })
                    .collect(),
                ..Rest::new(Duration::Measure)
            }));
            measure.voices.push(voice);
            measure
        })
        .collect();
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A direction on the first measure of a silent run keeps the multi-measure
/// rest whole and is drawn at its start; on a later measure it ends the run
/// before that measure, which opens the next one.
#[test]
fn a_direction_on_the_first_silent_measure_keeps_the_rest_whole() {
    let font = font_or_skip!();
    let layout_of =
        |score: &Score, opts: &EngraveOptions| engrave(score, &font, &NominalText, opts);
    let numbers = |layout: &otofu_engrave::layout::Layout| -> Vec<u32> {
        layout
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.staves.iter())
            .flat_map(|staff| staff.measures.iter())
            .map(|measure| measure.number)
            .collect()
    };
    let directions = |layout: &otofu_engrave::layout::Layout| -> usize {
        layout
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.marks())
            .filter(|mark| mark.role() == MarkRole::Direction)
            .count()
    };
    let dynamic = DirectionKind::Dynamic("p".into());

    let plain = layout_of(&silent_score(&[]), &options());
    assert_eq!(numbers(&plain), vec![1]);
    assert_eq!(directions(&plain), 0);

    let first = layout_of(&silent_score(&[(0, dynamic.clone())]), &options());
    assert_eq!(numbers(&first), vec![1], "the mark split the run");
    assert!(
        directions(&first) > 0,
        "the mark on the opener was not drawn"
    );

    // A gathered rest has no beats, so a mark written later in the first bar
    // still stands at the start rather than far along the run.
    let first_x = |layout: &otofu_engrave::layout::Layout| -> f32 {
        layout
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.marks())
            .find_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Direction => {
                    Some(glyph.position.x)
                }
                _ => None,
            })
            .expect("a dynamic glyph")
    };
    let mut later = silent_score(&[(0, dynamic.clone())]);
    let Event::Rest(rest) = &mut later.parts[0].staves[0].measures[0].voices[0].events[0] else {
        panic!("the first bar holds a rest");
    };
    rest.directions[0].offset = Beats::new(1, 2);
    let later = layout_of(&later, &options());
    assert_eq!(numbers(&later), vec![1]);
    assert!(
        (first_x(&later) - first_x(&first)).abs() < 1e-3,
        "an offset mark moved along the gathered rest"
    );

    let inside = layout_of(&silent_score(&[(3, dynamic.clone())]), &options());
    assert_eq!(numbers(&inside), vec![1, 4]);
    assert!(
        directions(&inside) > 0,
        "the mark opening the run was not drawn"
    );

    // A line that opens on the rest has nowhere to run, so it is not gathered.
    let hairpin = DirectionKind::HairpinStart {
        number: 1,
        shape: Hairpin::Crescendo,
    };
    let line = layout_of(&silent_score(&[(0, hairpin)]), &options());
    assert_eq!(numbers(&line), vec![1, 2]);

    // A forced break ends the run, whatever the source's rest says.
    let mut score = silent_score(&[]);
    score.parts[0].staves[0].measures[4].system_break = Some(Break::System);
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let broken = layout_of(&score, &opts);
    assert_eq!(numbers(&broken), vec![1, 5]);
    assert_eq!(broken.pages[0].systems.len(), 2);
}

#[test]
fn cross_voice_accidentals_engrave_as_expected() {
    let font = font_or_skip!();
    check(
        "cross_voice_accidentals",
        &cross_voice_accidental_score(),
        &font,
    );
}

/// The golden pins the geometry; this pins the rule, which is what a change to
/// the stacking would break first.
#[test]
fn two_voices_share_one_stack_of_accidentals() {
    let font = font_or_skip!();
    let layout = engrave(
        &cross_voice_accidental_score(),
        &font,
        &NominalText,
        &options(),
    );
    let mut accidentals: Vec<(f32, f32)> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Accidental => {
                Some((glyph.position.y, glyph.position.x))
            }
            _ => None,
        })
        .collect();
    // Every accidental of the fixture is on a line of its own, so ordering them
    // down the staff names them.
    accidentals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let x: Vec<f32> = accidentals.iter().map(|(_, x)| *x).collect();
    assert_eq!(
        x.len(),
        8,
        "expected one accidental per note that carries one"
    );
    let (a_sharp_5, g_sharp_5, f_sharp_5) = (x[0], x[1], x[2]);
    let (e_sharp_5, d_sharp_5) = (x[3], x[4]);
    let (c_sharp_5, a_sharp_4, b_sharp_3) = (x[5], x[6], x[7]);

    // A sixth apart or more, so one column holds both.
    assert_eq!(e_sharp_5, b_sharp_3);

    // Closer than that, so the lower one is pushed a column further out — far
    // enough that the two do not touch, a sharp being just under a space wide.
    assert!(
        f_sharp_5 - a_sharp_4 >= 1.0,
        "the first beat's accidentals are {} apart",
        f_sharp_5 - a_sharp_4
    );
    assert!(
        a_sharp_5 - c_sharp_5 >= 1.0,
        "the third beat's accidentals are {} apart",
        a_sharp_5 - c_sharp_5
    );
    assert!(
        g_sharp_5 - d_sharp_5 >= 1.0,
        "the fourth beat's accidentals are {} apart",
        g_sharp_5 - d_sharp_5
    );

    // The two beats whose lower voice holds a second measure from an origin a
    // notehead further out, which the voice beside it has to share or the
    // columns of the two would interleave.
    let step = f_sharp_5 - a_sharp_4;
    for (name, gap) in [
        ("third", a_sharp_5 - c_sharp_5),
        ("fourth", g_sharp_5 - d_sharp_5),
    ] {
        assert!(
            (gap - step).abs() < 1e-3,
            "the {name} beat steps {gap}, where the first steps {step}"
        );
    }
}

/// The golden pins where the mark lands; this pins that it lands on the note.
#[test]
fn a_dynamic_is_centred_on_the_note_it_marks() {
    let font = font_or_skip!();
    let layout = engrave(&direction_score(), &font, &NominalText, &options());
    let marks: Vec<&_> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .collect();
    let glyphs = |role: MarkRole| -> Vec<(f32, &'static str)> {
        marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == role => {
                    Some((glyph.position.x, glyph.glyph))
                }
                _ => None,
            })
            .collect()
    };
    let advance = |glyph: &str| font.advance_width(glyph).expect("a glyph the font has");

    let (head_x, head) = glyphs(MarkRole::Notehead)[0];
    let dynamic = glyphs(MarkRole::Direction);
    // The first dynamic of the fixture is the `pp` on that note.
    let run: f32 = dynamic
        .iter()
        .take_while(|(_, glyph)| *glyph == "dynamicPiano")
        .map(|(_, glyph)| advance(glyph))
        .sum();
    assert!(run > 0.0, "no dynamic was set");
    let middle = dynamic[0].0 + run * 0.5;
    assert!(
        (middle - (head_x + advance(head) * 0.5)).abs() < 1e-3,
        "the dynamic is centred on {middle}, the notehead on {}",
        head_x + advance(head) * 0.5
    );
}

/// An ending carried onto a new system reopens past what that system reprints.
#[test]
fn a_reopened_ending_clears_the_clef() {
    let font = font_or_skip!();
    // Pinned to factor 1: where the greedy break falls decides whether an
    // ending is carried onto a new system. This one opens on the last bar of
    // the second and closes in the third.
    let mut opts = options();
    opts.system.least_stretch = 1.0;
    let mut score = repeat_score();
    let measures = &mut score.parts[0].staves[0].measures;
    measures[16].ending_start = measures[18].ending_start.take();
    let layout = engrave(&score, &font, &NominalText, &opts);
    // A bracket that opens on its own system hooks downwards where it starts.
    // One carried over from the system before does not, which is how the two
    // are told apart here.
    let ends = |system: &SystemLayout, vertical: bool| -> Vec<f32> {
        system
            .marks()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line)
                    if line.role == MarkRole::Ending && (line.from.x == line.to.x) == vertical =>
                {
                    Some(line.from.x)
                }
                _ => None,
            })
            .collect()
    };
    let carried = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .find_map(|system| {
            let hooks = ends(system, true);
            let opened = ends(system, false)
                .into_iter()
                .find(|x| !hooks.iter().any(|hook| (hook - x).abs() < 1e-3))?;
            Some((system, opened))
        });
    let (system, opened) = carried.expect("no ending was carried onto a new system");
    let clef = system
        .staves
        .iter()
        .flat_map(|staff| staff.measures.iter())
        .flat_map(|measure| measure.marks.iter())
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Clef => Some(glyph.position.x),
            _ => None,
        })
        .fold(f32::MAX, f32::min);
    assert!(
        opened > clef,
        "the ending opens at {opened}, on the clef at {clef}"
    );
}

/// The golden pins where the count lands; this pins which repeats get one.
#[test]
fn only_a_repeat_played_more_than_twice_is_counted() {
    let font = font_or_skip!();
    let layout = engrave(&repeat_score(), &font, &NominalText, &options());
    let marks: Vec<&Mark> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .collect();
    let counts: Vec<f32> = marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content.starts_with('\u{00d7}') => Some(text.position.y),
            _ => None,
        })
        .collect();
    // The fixture repeats twice at one barline and three times at another;
    // only the second is worth printing.
    assert_eq!(counts.len(), 1);

    // That barline also closes an ending, so the count has to stand over the
    // bracket rather than inside it.
    let bracket = marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Ending => {
                Some(line.from.y.min(line.to.y))
            }
            _ => None,
        })
        .fold(f32::MAX, f32::min);
    assert!(
        counts[0] < bracket,
        "the count sits at {}, below the bracket at {bracket}",
        counts[0]
    );
}

/// A declared rest is gathered where a detected one could not be, and an empty
/// measure with nothing declared over it is still left alone.
#[test]
fn a_declared_rest_gathers_measures_the_source_left_empty() {
    let font = font_or_skip!();
    let score = declared_rest_score();
    let numbers = |score: &Score| -> Vec<u32> {
        engrave(score, &font, &NominalText, &options())
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.staves.iter())
            .flat_map(|staff| staff.measures.iter())
            .map(|measure| measure.number)
            .collect()
    };
    assert_eq!(numbers(&score), vec![1, 2, 6]);

    // Without the declaration the same measures say nothing, and an omission
    // is not something to read silence into.
    let mut undeclared = score.clone();
    undeclared.parts[0].staves[0].measures[1].multiple_rest = None;
    assert_eq!(numbers(&undeclared), vec![1, 2, 3, 4, 5, 6]);
}

#[test]
fn grace_notes_engrave_as_expected() {
    let font = font_or_skip!();
    check("grace_notes", &grace_score(), &font);
}

/// The golden pins the geometry; this pins that the graces stay inside the
/// measure they ornament, which is the one thing their width has to buy.
#[test]
fn graces_stand_left_of_their_note_and_right_of_the_music_start() {
    let font = font_or_skip!();
    let layout = engrave(&grace_score(), &font, &NominalText, &options());
    let measure = &layout.pages[0].systems[0].staves[0].measures[0];
    let heads: Vec<(f32, f32)> = measure
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                Some((glyph.position.x, glyph.scale))
            }
            _ => None,
        })
        .collect();
    let (graces, notes): (Vec<_>, Vec<_>) = heads.iter().partition(|(_, scale)| *scale < 1.0);
    assert_eq!(graces.len(), 4, "one, one, then two");

    // The graces on the first note share the measure's opening with the clef,
    // key and metre it reprints, so what they have to clear is the right edge
    // of the last of those, not the left edge of the first.
    let prefix = measure
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if matches!(
                    glyph.role,
                    MarkRole::Clef | MarkRole::KeySignature | MarkRole::TimeSignature
                ) =>
            {
                Some(glyph.position.x + font.advance_width(glyph.glyph).unwrap_or(0.0))
            }
            _ => None,
        })
        .fold(f32::MIN, f32::max);
    let ink = measure
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.scale < 1.0 => Some(glyph.position.x),
            _ => None,
        })
        .fold(f32::MAX, f32::min);
    assert!(
        ink > prefix,
        "a grace starts at {ink}, on the measure's opening which ends at {prefix}"
    );
    for (x, _) in &graces {
        assert!(
            notes.iter().any(|(note, _)| note > x),
            "a grace at {x} has no note after it"
        );
    }
}

#[test]
fn cue_notes_engrave_as_expected() {
    let font = font_or_skip!();
    check("cue_notes", &cue_score(), &font);
}

/// Everything a cue note is made of is drawn at the cue size, and the control
/// beside them is not.
#[test]
fn a_cue_note_draws_at_cue_size() {
    let font = font_or_skip!();
    let mut score = cue_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let full = Metrics::new(&font, &NominalText);
    let scale = full.cue_scale;
    // The engraver's stem length for a full-sized note, which is private.
    let stem_length = 3.5 * scale;
    let stem_thickness = full.stem * scale;

    let glyph_scale = |mark: &Mark| match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.scale,
        _ => panic!("expected a glyph mark"),
    };
    let sharp = chord_at(&score, 0, 0, 0, 0);
    let flagged = chord_at(&score, 0, 0, 0, 1);
    let control = chord_at(&score, 0, 0, 0, 4);
    for chord in [sharp, flagged, chord_at(&score, 0, 0, 0, 3)] {
        let head = mark_of(staff, MarkRole::Notehead, chord.notes[0].id);
        assert!((glyph_scale(head) - scale).abs() < 1e-3);
    }
    let control_head = mark_of(staff, MarkRole::Notehead, control.notes[0].id);
    assert_eq!(glyph_scale(control_head), 1.0);

    let accidental = mark_of(staff, MarkRole::Accidental, sharp.notes[0].id);
    assert!((glyph_scale(accidental) - scale).abs() < 1e-3);
    let flag = mark_of(staff, MarkRole::Flag, flagged.id);
    assert!((glyph_scale(flag) - scale).abs() < 1e-3);
    let dot = mark_of(
        staff,
        MarkRole::AugmentationDot,
        chord_at(&score, 0, 0, 0, 3).notes[0].id,
    );
    assert!((glyph_scale(dot) - scale).abs() < 1e-3);
    let rest = mark_of(staff, MarkRole::Rest, rest_at(&score, 0, 0, 0, 2).id);
    assert!((glyph_scale(rest) - scale).abs() < 1e-3);

    // The C sharp's stem is the one whose natural length is not stretched to
    // the middle line.
    let MarkKind::Line(stem) = &mark_of(staff, MarkRole::Stem, sharp.id).kind else {
        panic!("a stem is a line");
    };
    let head_y = match &mark_of(staff, MarkRole::Notehead, sharp.notes[0].id).kind {
        MarkKind::Glyph(glyph) => glyph.position.y,
        _ => unreachable!(),
    };
    assert!(
        ((stem.to.y - head_y).abs() - stem_length).abs() < 1e-3,
        "the stem runs {} from its head",
        (stem.to.y - head_y).abs()
    );
    assert!((stem.thickness - stem_thickness).abs() < 1e-3);
}

/// A source that states the cue size takes it over the engraver's own.
#[test]
fn a_source_cue_size_sets_the_scale() {
    let font = font_or_skip!();
    let mut score = cue_score();
    score.assign_ids();
    let mut opts = options();
    opts.cues.size = Some(0.66);
    let layout = engrave(&score, &font, &NominalText, &opts);
    let staff = &layout.pages[0].systems[0].staves[0];
    let head = mark_of(
        staff,
        MarkRole::Notehead,
        chord_at(&score, 0, 0, 0, 0).notes[0].id,
    );
    match &head.kind {
        MarkKind::Glyph(glyph) => assert!((glyph.scale - 0.66).abs() < 1e-3),
        _ => panic!("expected a glyph mark"),
    }
}

#[test]
fn cue_beams_engrave_as_expected() {
    let font = font_or_skip!();
    check("cue_beams", &cue_beams_score(), &font);
}

/// The vertical thickness of a beam's filled quadrilateral, and the y of its
/// first corner, which is where one beam level starts.
fn beam_thickness_and_start(mark: &Mark) -> (f32, f32) {
    let MarkKind::Path(path) = &mark.kind else {
        panic!("a beam is a path");
    };
    let points: Vec<Point> = path
        .path
        .commands
        .iter()
        .filter_map(|command| match command {
            PathCommand::MoveTo(point) | PathCommand::LineTo(point) => Some(*point),
            _ => None,
        })
        .collect();
    ((points[3].y - points[0].y).abs(), points[0].y)
}

/// A group of cue notes draws each beam, and the gap between two, at the cue
/// size; the group of full eighths beside it keeps the full values.
#[test]
fn a_group_of_cue_notes_draws_cue_sized_beams() {
    let font = font_or_skip!();
    let mut score = cue_beams_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let full = Metrics::new(&font, &NominalText);
    let scale = full.cue_scale;

    let cue_beams = marks_of(staff, MarkRole::Beam, chord_at(&score, 0, 0, 0, 0).id);
    assert_eq!(cue_beams.len(), 2, "four sixteenths carry two beams");
    let (thickness, first_start) = beam_thickness_and_start(cue_beams[0]);
    let (_, second_start) = beam_thickness_and_start(cue_beams[1]);
    assert!((thickness - full.beam * scale).abs() < 1e-3);
    let gap = (second_start - first_start).abs() - thickness;
    assert!((gap - full.beam_gap * scale).abs() < 1e-3, "gap {gap}");

    let full_beams = marks_of(staff, MarkRole::Beam, chord_at(&score, 0, 0, 0, 4).id);
    assert_eq!(full_beams.len(), 1);
    let (thickness, _) = beam_thickness_and_start(full_beams[0]);
    assert!((thickness - full.beam).abs() < 1e-3);
}

/// A group that holds a full-sized note as well keeps full beams.
#[test]
fn a_group_mixing_cue_and_full_notes_draws_full_beams() {
    let font = font_or_skip!();
    let mut score = cue_beams_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let full = Metrics::new(&font, &NominalText);

    let beams = marks_of(staff, MarkRole::Beam, chord_at(&score, 0, 0, 0, 8).id);
    assert_eq!(beams.len(), 1);
    let (thickness, _) = beam_thickness_and_start(beams[0]);
    assert!((thickness - full.beam).abs() < 1e-3);
}

/// A quarter-note chord with a finger number written against each of its
/// notes: `(step, octave, text, side)`.
fn fingered_chord(notes: &[(Step, i8, &str, Option<Placement>)]) -> Chord {
    let mut chord = Chord::single(
        Pitch::new(notes[0].0, 0, notes[0].1),
        Duration::new(NoteValue::Quarter),
    );
    chord.notes.clear();
    for &(step, octave, text, placement) in notes {
        let mut note = Note::new(Pitch::new(step, 0, octave));
        note.fingering = Some(Fingering {
            text: text.into(),
            placement,
        });
        chord.notes.push(note);
    }
    chord
}

fn treble_measure(time: TimeSignature, events: Vec<Event>) -> Measure {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(time);
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events = events;
    measure.voices.push(voice);
    measure
}

/// Five quarters: a down stem, an up stem, a chord fingered 1, 3 and 5, a
/// staccato note whose fingering is written below, and a two-digit fingering.
fn fingering_score() -> Score {
    let mut staccato = fingered_chord(&[(Step::G, 4, "2", Some(Placement::Below))]);
    staccato.articulations = vec![Articulation::Staccato];
    let measure = treble_measure(
        TimeSignature::new(5, 4),
        vec![
            Event::Chord(fingered_chord(&[(Step::C, 5, "1", None)])),
            Event::Chord(fingered_chord(&[(Step::E, 4, "3", None)])),
            Event::Chord(fingered_chord(&[
                (Step::C, 4, "1", None),
                (Step::E, 4, "3", None),
                (Step::G, 4, "5", None),
            ])),
            Event::Chord(staccato),
            Event::Chord(fingered_chord(&[(Step::F, 4, "12", None)])),
        ],
    );
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn fingerings_engrave_as_expected() {
    let font = font_or_skip!();
    check("fingering", &fingering_score(), &font);
}

/// The ink of a fingering glyph as `(top, bottom)`, `y` down.
fn glyph_ink(metrics: &Metrics, mark: &Mark) -> (f32, f32) {
    let MarkKind::Glyph(glyph) = &mark.kind else {
        panic!("expected a glyph mark");
    };
    let (above, below) = metrics.vertical_extent(glyph.glyph);
    (glyph.position.y + above, glyph.position.y + below)
}

#[test]
fn every_fingering_glyph_is_in_the_font() {
    let font = font_or_skip!();
    // The first character has no fingering glyph and is skipped.
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(
            TimeSignature::new(1, 4),
            vec![Event::Chord(fingered_chord(&[(
                Step::E,
                4,
                "z0123456789()[]pimacxtT",
                None,
            )]))],
        )])],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let marks = marks_of(
        staff,
        MarkRole::Fingering,
        chord_at(&score, 0, 0, 0, 0).notes[0].id,
    );
    assert_eq!(marks.len(), 22);
    for mark in marks {
        assert!(
            font.glyph_id(glyph_name(mark)).is_ok(),
            "{} is not in the font",
            glyph_name(mark)
        );
    }
}

#[test]
fn a_fingering_over_an_up_stem_clears_its_tip() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // A forced up stem on C5 ends well above the staff, so only the fingering
    // clearing the tip, not the staff edge, can keep the two apart.
    let mut chord = fingered_chord(&[(Step::C, 5, "3", None)]);
    chord.stem = StemDirection::Up;
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(
            TimeSignature::new(1, 4),
            vec![Event::Chord(chord)],
        )])],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let chord = chord_at(&score, 0, 0, 0, 0);
    let stem = marks_of(staff, MarkRole::Stem, chord.id);
    let MarkKind::Line(stem) = &stem[0].kind else {
        panic!("a stem is a line");
    };
    let tip = stem.from.y.min(stem.to.y);
    assert!(tip < staff.top, "the stem should end above the staff");
    let finger = marks_of(staff, MarkRole::Fingering, chord.notes[0].id);
    let (_, bottom) = glyph_ink(&metrics, finger[0]);
    assert!(
        bottom < tip,
        "the fingering ({bottom}) reaches the tip ({tip})"
    );
}

#[test]
fn a_chords_fingerings_stack_in_pitch_order() {
    let font = font_or_skip!();
    let mut score = fingering_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let chord = chord_at(&score, 0, 0, 0, 2);
    let y = |index: usize| -> f32 {
        match &marks_of(staff, MarkRole::Fingering, chord.notes[index].id)[0].kind {
            MarkKind::Glyph(glyph) => glyph.position.y,
            _ => panic!("expected a glyph mark"),
        }
    };
    // `y` runs down, so the outermost fingering has the smallest value.
    assert!(
        y(2) < y(1) && y(1) < y(0),
        "5, 3 and 1 stand at {}, {} and {}",
        y(2),
        y(1),
        y(0)
    );
}

#[test]
fn a_fingering_stands_outside_a_staccato() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // The stem is up, so the staccato sits below the note, and so does the
    // fingering, which has to clear it. D4 puts both outside the staff.
    let mut chord = fingered_chord(&[(Step::D, 4, "2", Some(Placement::Below))]);
    chord.articulations = vec![Articulation::Staccato];
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(
            TimeSignature::new(1, 4),
            vec![Event::Chord(chord)],
        )])],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let chord = chord_at(&score, 0, 0, 0, 0);
    let staccato = marks_of(staff, MarkRole::Articulation, chord.id);
    let finger = marks_of(staff, MarkRole::Fingering, chord.notes[0].id);
    let (_, staccato_bottom) = glyph_ink(&metrics, staccato[0]);
    let (finger_top, _) = glyph_ink(&metrics, finger[0]);
    assert!(
        staccato_bottom > staff.top + 4.0,
        "the staccato should stand outside the staff for this to mean anything"
    );
    assert!(
        finger_top > staccato_bottom,
        "the fingering ({finger_top}) overlaps the staccato ({staccato_bottom})"
    );
}

#[test]
fn a_fingering_on_a_pianos_lower_staff_goes_below() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let upper = treble_measure(
        TimeSignature::new(1, 4),
        vec![Event::Chord(fingered_chord(&[(Step::D, 5, "2", None)]))],
    );
    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.attributes.key = Some(Key::C_MAJOR);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(5);
    voice
        .events
        .push(Event::Chord(fingered_chord(&[(Step::D, 3, "2", None)])));
    lower.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];

    let upper_note = chord_at(&score, 0, 0, 0, 0).notes[0].id;
    let (_, upper_bottom) = glyph_ink(
        &metrics,
        marks_of(&system.staves[0], MarkRole::Fingering, upper_note)[0],
    );
    assert!(
        upper_bottom < system.staves[0].top,
        "the upper staff's goes above"
    );

    let lower_note = chord_at(&score, 1, 0, 0, 0).notes[0].id;
    let (lower_top, _) = glyph_ink(
        &metrics,
        marks_of(&system.staves[1], MarkRole::Fingering, lower_note)[0],
    );
    assert!(
        lower_top > system.staves[1].top + 4.0,
        "the lower staff's goes below"
    );
}

/// A page-space box as `(left, right, top, bottom)`, `y` down.
type InkBox = (f32, f32, f32, f32);

fn boxes_overlap(a: InkBox, b: InkBox) -> bool {
    a.0 < b.1 && b.0 < a.1 && a.2 < b.3 && b.2 < a.3
}

/// The box a glyph mark's ink covers.
fn glyph_box(metrics: &Metrics, mark: &Mark) -> InkBox {
    let MarkKind::Glyph(glyph) = &mark.kind else {
        panic!("expected a glyph mark");
    };
    let (above, below) = metrics.vertical_extent(glyph.glyph);
    let x = glyph.position.x;
    (
        x,
        x + metrics.width(glyph.glyph) * glyph.scale,
        glyph.position.y + above * glyph.scale,
        glyph.position.y + below * glyph.scale,
    )
}

/// Two voices of eight beamed eighths on one staff, every note fingered: the
/// upper voice stands high with its stems up, the lower low with them down.
/// `upper` and `lower` are the sides the voices' fingerings name.
fn two_fingered_voices_score(upper: Option<Placement>, lower: Option<Placement>) -> Score {
    let voice = |number: u8, notes: [(Step, i8); 8], side: Option<Placement>| {
        let mut voice = Voice::new(number);
        for (index, (step, octave)) in notes.into_iter().enumerate() {
            let text = (index % 5 + 1).to_string();
            let mut chord = fingered_chord(&[(step, octave, &text, side)]);
            chord.duration = Duration::new(NoteValue::Eighth);
            chord.beams = vec![match index % 4 {
                0 => BeamAction::Begin,
                3 => BeamAction::End,
                _ => BeamAction::Continue,
            }];
            voice.events.push(Event::Chord(chord));
        }
        voice
    };
    let mut measure = treble_measure(TimeSignature::new(4, 4), Vec::new());
    measure.voices = vec![
        voice(
            1,
            [
                (Step::C, 5),
                (Step::E, 5),
                (Step::D, 5),
                (Step::F, 5),
                (Step::G, 5),
                (Step::E, 5),
                (Step::C, 5),
                (Step::D, 5),
            ],
            upper,
        ),
        voice(
            2,
            [
                (Step::E, 4),
                (Step::G, 4),
                (Step::F, 4),
                (Step::A, 4),
                (Step::G, 4),
                (Step::E, 4),
                (Step::D, 4),
                (Step::C, 4),
            ],
            lower,
        ),
    ];
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn a_fingering_without_a_side_in_a_lower_voice_goes_below_its_notes() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for (lower, lower_below) in [
        (None, true),
        (Some(Placement::Below), true),
        (Some(Placement::Above), false),
    ] {
        let mut score = two_fingered_voices_score(None, lower);
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        for (voice, below) in [(0, false), (1, lower_below)] {
            for event in 0..8 {
                let note = &chord_at(&score, 0, 0, voice, event).notes[0];
                let finger = marks_of(staff, MarkRole::Fingering, note.id);
                let head = marks_of(staff, MarkRole::Notehead, note.id);
                assert_eq!((finger.len(), head.len()), (1, 1));
                let (finger_top, finger_bottom) = glyph_ink(&metrics, finger[0]);
                let (head_top, head_bottom) = glyph_ink(&metrics, head[0]);
                if below {
                    assert!(
                        finger_top > head_bottom,
                        "voice {voice} event {event}: the digit at {finger_top} is not under its note"
                    );
                } else {
                    assert!(
                        finger_bottom < head_top,
                        "voice {voice} event {event}: the digit at {finger_bottom} is not over its note"
                    );
                }
            }
        }
    }
}

#[test]
fn fingerings_of_two_voices_stand_clear_of_each_others_ink() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let sides = [
        (None, None),
        (Some(Placement::Above), Some(Placement::Above)),
        (Some(Placement::Below), Some(Placement::Below)),
        (Some(Placement::Below), Some(Placement::Above)),
    ];
    for (upper, lower) in sides {
        let mut score = two_fingered_voices_score(upper, lower);
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let marks: Vec<&Mark> = staff
            .measures
            .iter()
            .flat_map(|measure| measure.marks.iter())
            .collect();

        let digits: Vec<InkBox> = marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Fingering)
            .map(|mark| glyph_box(&metrics, mark))
            .collect();
        assert_eq!(digits.len(), 16, "{upper:?} and {lower:?}");
        for (index, &digit) in digits.iter().enumerate() {
            for &other in &digits[index + 1..] {
                assert!(
                    !boxes_overlap(digit, other),
                    "{upper:?} and {lower:?}: two fingerings overlap at {digit:?}"
                );
            }
            for mark in &marks {
                let ink: InkBox = match &mark.kind {
                    MarkKind::Glyph(_) if mark.role() == MarkRole::Notehead => {
                        glyph_box(&metrics, mark)
                    }
                    MarkKind::Line(line) if line.role == MarkRole::Stem => {
                        let half = line.thickness * 0.5;
                        (
                            line.from.x - half,
                            line.from.x + half,
                            line.from.y.min(line.to.y),
                            line.from.y.max(line.to.y),
                        )
                    }
                    MarkKind::Path(path) if path.role == MarkRole::Beam => {
                        // A parallelogram with vertical ends, so the ink over
                        // the digit's width is read at its two edges.
                        let corners: Vec<Point> = path
                            .path
                            .commands
                            .iter()
                            .filter_map(|command| match command {
                                PathCommand::MoveTo(point) | PathCommand::LineTo(point) => {
                                    Some(*point)
                                }
                                _ => None,
                            })
                            .collect();
                        let (start, end, far) = (corners[0], corners[1], corners[3]);
                        let drop = far.y - start.y;
                        let (from, to) = (digit.0.max(start.x), digit.1.min(end.x));
                        let y_at = |x: f32| {
                            start.y + (end.y - start.y) * (x - start.x) / (end.x - start.x)
                        };
                        let (a, b) = (y_at(from), y_at(to));
                        (
                            from,
                            to,
                            a.min(b).min(a + drop).min(b + drop),
                            a.max(b).max(a + drop).max(b + drop),
                        )
                    }
                    _ => continue,
                };
                assert!(
                    !boxes_overlap(digit, ink),
                    "{upper:?} and {lower:?}: the fingering {digit:?} covers {:?} at {ink:?}",
                    mark.role()
                );
            }
        }
    }
}

/// Two eighths beamed with their stems up, the first fingered above and given
/// a fermata, the second fingered above and given a trill.
fn beamed_fingerings_with_marks_score() -> Score {
    beamed_fingerings_with_marks_placed(Placement::Above)
}

fn beamed_fingerings_with_marks_placed(placement: Placement) -> Score {
    let events = [(Step::E, 4), (Step::G, 4)]
        .into_iter()
        .enumerate()
        .map(|(index, (step, octave))| {
            let mut chord = fingered_chord(&[(step, octave, "3", Some(placement))]);
            chord.duration = Duration::new(NoteValue::Eighth);
            chord.stem = StemDirection::Up;
            chord.beams = vec![if index == 0 {
                BeamAction::Begin
            } else {
                BeamAction::End
            }];
            if index == 0 {
                chord.fermata = Some(Fermata::default());
            } else {
                chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
            }
            Event::Chord(chord)
        })
        .collect();
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(TimeSignature::new(1, 4), events)])],
        ..Score::default()
    }
}

#[test]
fn a_fermata_or_ornament_over_a_beamed_fingering_clears_the_beam_once() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = beamed_fingerings_with_marks_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // The fingering already stands outside the beam, so the mark above it is
    // the usual half space from the fingering, with no beam thickness added.
    for (event, role) in [(0, MarkRole::Fermata), (1, MarkRole::Ornament)] {
        let chord = chord_at(&score, 0, 0, 0, event);
        let finger = marks_of(staff, MarkRole::Fingering, chord.notes[0].id);
        let mark = marks_of(staff, role, chord.id);
        let (finger_top, _) = glyph_ink(&metrics, finger[0]);
        let (_, mark_bottom) = glyph_ink(&metrics, mark[0]);
        assert!(
            (finger_top - mark_bottom - 0.5).abs() < 1e-3,
            "{role:?} stands {} above the fingering",
            finger_top - mark_bottom
        );
    }
}

/// A fingering on the side away from the beam leaves the beam the outermost
/// ink, so a fermata or trill over the beam still clears it as it does with no
/// fingering at all.
#[test]
fn a_fingering_away_from_the_beam_leaves_the_beam_cleared() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let bottoms = |score: &mut Score| -> Vec<f32> {
        score.assign_ids();
        let layout = engrave(score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        [(0, MarkRole::Fermata), (1, MarkRole::Ornament)]
            .into_iter()
            .map(|(event, role)| {
                let chord = chord_at(score, 0, 0, 0, event);
                glyph_ink(&metrics, marks_of(staff, role, chord.id)[0]).1
            })
            .collect()
    };
    let mut below = beamed_fingerings_with_marks_placed(Placement::Below);
    let mut bare = beamed_fingerings_with_marks_placed(Placement::Below);
    for event in &mut bare.parts[0].staves[0].measures[0].voices[0].events {
        if let Event::Chord(chord) = event {
            for note in &mut chord.notes {
                note.fingering = None;
            }
        }
    }
    for (with, without) in bottoms(&mut below).into_iter().zip(bottoms(&mut bare)) {
        assert!(
            (with - without).abs() < 1e-3,
            "a fingering below moved the mark over the beam: {with} against {without}"
        );
    }
}

#[test]
fn repeats_engrave_as_expected() {
    let font = font_or_skip!();
    check("repeats", &repeat_score(), &font);
}

/// The bracket over a last-time bar is written open, and whether it is drawn
/// open is a habit. Both are pinned, and so is the one place neither reaches:
/// a bracket carried over a system break, which is open for a reason no habit
/// answers.
#[test]
fn a_last_time_bar_is_closed_off_only_where_the_settings_ask() {
    let font = font_or_skip!();
    let hooks = |options: &EngraveOptions| -> usize {
        engrave(&repeat_score(), &font, &NominalText, options)
            .pages
            .iter()
            .flat_map(|page| page.systems.iter())
            .flat_map(|system| system.marks())
            .filter(|mark| match &mark.kind {
                // A hook is the vertical half of the bracket.
                MarkKind::Line(line) => {
                    line.role == MarkRole::Ending && (line.from.x - line.to.x).abs() < 1e-4
                }
                _ => false,
            })
            .count()
    };
    let hooked = EngraveOptions {
        endings: EndingStyle {
            left_open: LeftOpenEnding::Hooked,
        },
        ..options()
    };
    // One ending in the fixture is left open where the music carries on past
    // it. The other two close off, and the bracket the system break splits is
    // open for a reason the habit does not answer, so neither gains a hook.
    assert_eq!(hooks(&hooked), hooks(&options()) + 1);
}

#[test]
fn part_groups_engrave_as_expected() {
    let font = font_or_skip!();
    check("part_groups", &grouped_score(), &font);
}

/// The golden pins where the names land; this pins why, so that a change of
/// font metrics or of gap cannot quietly let one run into the margin.
#[test]
fn group_names_stand_outside_the_part_names_and_inside_the_margin() {
    let font = font_or_skip!();
    let options = options();
    let layout = engrave(&grouped_score(), &font, &NominalText, &options);
    let system = &layout.pages[0].systems[0];

    // Names are right-aligned, so the position is the right edge and the width
    // is what reaches back from it.
    let labels: Vec<(&str, f32, f32)> = system
        .marks()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text)
                if matches!(text.role, MarkRole::PartName | MarkRole::GroupName) =>
            {
                let width = NominalText.width(&text.content, false, false) * text.size;
                Some((
                    text.content.as_str(),
                    text.position.x - width,
                    text.position.x,
                ))
            }
            _ => None,
        })
        .collect();
    let label = |name: &str| {
        *labels
            .iter()
            .find(|(content, _, _)| *content == name)
            .unwrap_or_else(|| panic!("{name} was not written beside the system"))
    };

    let margin = options.page.margins.left / layout.pages[0].staff_space_mm;
    for (name, left, _) in &labels {
        assert!(*left >= margin, "{name} starts at {left}, past {margin}");
    }

    // Each family stands outside the parts it holds and outside the sub-group
    // inside it, and the two outermost families share one column.
    assert!(label("Woodwinds").2 <= label("Flute").1);
    assert!(label("Violins").2 <= label("Violin I").1);
    assert!(label("Violins").2 <= label("Violin II").1);
    assert!(label("Strings").2 <= label("Violins").1);
    assert!(label("Strings").2 <= label("Violoncello").1);
    assert_eq!(label("Strings").2, label("Woodwinds").2);
}

/// A group of one part, which labels a staff that holds two players, draws no
/// symbol and takes no column of its own: its name stands right of the part's,
/// next to the staff, and the staves keep the spacing of a score that declares
/// no families.
#[test]
fn a_group_of_one_part_is_named_beside_its_part_without_a_symbol() {
    let font = font_or_skip!();
    let options = options();
    let mut score = twinned_group_score();
    score.groups = vec![PartGroup {
        first: 0,
        end: 1,
        symbol: GroupSymbol::None,
        name: Some("1 / 2".into()),
        abbreviation: Some("1/2".into()),
        ..PartGroup::default()
    }];
    let layout = engrave(&score, &font, &NominalText, &options);
    let system = &layout.pages[0].systems[0];

    let label = |system: &SystemLayout, content: &str| {
        let text = system
            .marks()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.content == content => Some(text),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{content} was not written beside the system"));
        let width = NominalText.width(&text.content, false, false) * text.size;
        (text.role, text.position.x - width, text.position.x)
    };
    let (role, left, right) = label(system, "1 / 2");
    assert_eq!(role, MarkRole::GroupName);
    let (_, _, name_right) = label(system, "Violin I");
    assert!(name_right < left, "the label must stand right of the name");
    assert!(
        right <= system.left,
        "the label must stand left of the staff"
    );

    let drawn = |role: MarkRole| {
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .any(|mark| mark.role() == role)
    };
    assert!(!drawn(MarkRole::Bracket) && !drawn(MarkRole::Brace));

    // The indent is the one the part's name would take if it read as the
    // two texts set together.
    let mut combined = twinned_group_score();
    combined.groups.clear();
    combined.parts[0].name = Some("Violin I 1 / 2".into());
    let joined = engrave(&combined, &font, &NominalText, &options);
    assert!((joined.pages[0].systems[0].left - system.left).abs() < 1e-3);

    let mut ungrouped = twinned_group_score();
    ungrouped.groups.clear();
    let plain = engrave(&ungrouped, &font, &NominalText, &options);
    let tops = |layout: &Layout| -> Vec<f32> {
        layout.pages[0].systems[0]
            .staves
            .iter()
            .map(|staff| staff.top)
            .collect()
    };
    assert_eq!(tops(&layout), tops(&plain));
}

/// Later systems carry the abbreviations, and a label without one is left
/// off them.
#[test]
fn a_group_of_one_part_is_named_beside_its_abbreviation_on_later_systems() {
    let font = font_or_skip!();
    let options = options();
    let mut score = twinned_group_score();
    for part in &mut score.parts {
        let measure = part.staves[0].measures[0].clone();
        part.staves[0].measures = (1..=40)
            .map(|number| {
                let mut copy = measure.clone();
                copy.number = number;
                copy
            })
            .collect();
    }
    score.groups = vec![
        PartGroup {
            first: 0,
            end: 1,
            symbol: GroupSymbol::None,
            name: Some("1 / 2".into()),
            abbreviation: Some("1/2".into()),
            ..PartGroup::default()
        },
        PartGroup {
            first: 1,
            end: 2,
            symbol: GroupSymbol::None,
            name: Some("Solo".into()),
            ..PartGroup::default()
        },
    ];
    let layout = engrave(&score, &font, &NominalText, &options);
    let systems = &layout.pages[0].systems;
    assert!(systems.len() > 1, "the fixture must break at least once");

    let extent = |system: &SystemLayout, content: &str| {
        system
            .marks()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.content == content => {
                    let width = NominalText.width(content, false, false) * text.size;
                    Some((text.position.x - width, text.position.x))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{content} was not written beside the system"))
    };
    let (_, name_right) = extent(&systems[1], "Vln. I");
    let (label_left, label_right) = extent(&systems[1], "1/2");
    assert!(name_right < label_left && label_right <= systems[1].left);
    assert!(
        !systems[1].marks().any(|mark| matches!(
            &mark.kind,
            MarkKind::Text(text) if text.content == "Solo"
        )),
        "a label without an abbreviation stays on the first system"
    );
}

#[test]
fn spacers_engrave_as_expected() {
    let font = font_or_skip!();
    check("spacers", &spacer_score(), &font);
}

#[test]
fn articulations_engrave_as_expected() {
    let font = font_or_skip!();
    check("articulations", &articulation_score(), &font);
}

/// A breath mark follows its note, so it takes no place in the stack of marks
/// over the note, and the marks that are over the note stay where they were.
#[test]
fn a_breath_mark_does_not_move_the_marks_over_its_note() {
    let font = font_or_skip!();
    let text = NominalText;
    let drawn = |marks: &[Articulation]| {
        let mut chord = Chord::single(Pitch::new(Step::E, 0, 5), Duration::new(NoteValue::Whole));
        chord.articulations = marks.to_vec();
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        let mut score = Score {
            parts: vec![part(vec![measure])],
            ..Score::default()
        };
        score.assign_ids();
        let layout = engrave(&score, &font, &text, &options());
        layout.pages[0].systems[0].staves[0].measures[0]
            .marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Articulation => {
                    Some(format!("{} {:?}", glyph.glyph, glyph.position))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let plain = drawn(&[Articulation::Staccato]);
    assert_eq!(plain.len(), 1);
    assert_eq!(
        drawn(&[
            Articulation::BreathMark(BreathShape::Comma),
            Articulation::Staccato
        ]),
        plain
    );
}

/// Four quarters: a staccato note with a comma, a caesura, a bare note, and a
/// tick on the last note of the bar.
fn breath_score() -> Score {
    let note = |marks: Vec<Articulation>| {
        let mut chord = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
        chord.articulations = marks;
        Event::Chord(chord)
    };
    let measure = treble_measure(
        TimeSignature::new(4, 4),
        vec![
            note(vec![
                Articulation::Staccato,
                Articulation::BreathMark(BreathShape::Comma),
            ]),
            note(vec![Articulation::Caesura(CaesuraShape::Normal)]),
            note(vec![]),
            note(vec![Articulation::BreathMark(BreathShape::Tick)]),
        ],
    );
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn breath_marks_engrave_as_expected() {
    let font = font_or_skip!();
    check("breath_marks", &breath_score(), &font);
}

/// The marks of a chord that stand after it, wherever on `staff` they were drawn.
fn following_marks(staff: &StaffLayout, id: Id) -> Vec<&Mark> {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| {
            mark.role() == MarkRole::BreathMark && mark.source.is_some_and(|source| source.id == id)
        })
        .collect()
}

#[test]
fn a_breath_mark_stands_between_its_note_and_the_next() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = breath_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let head_width = metrics.width("noteheadBlack");
    let first = chord_at(&score, 0, 0, 0, 0);
    let next = chord_at(&score, 0, 0, 0, 1);
    let right = notehead_position(staff, first.notes[0].id).x + head_width;
    let next_left = notehead_position(staff, next.notes[0].id).x;

    let marks = following_marks(staff, first.id);
    assert_eq!(marks.len(), 1);
    assert_eq!(glyph_name(marks[0]), "breathMarkComma");
    let ink = bounds(marks[0], &metrics);
    assert!(
        ink.left > right && ink.right < next_left,
        "the breath mark spans {}..{} between {right} and {next_left}",
        ink.left,
        ink.right
    );
    assert!(
        (ink.bottom - (staff.top - 0.5)).abs() < 1e-3,
        "the breath mark's ink bottom is {}, not half a space over the top line {}",
        ink.bottom,
        staff.top
    );
}

/// An unbeamed eighth or sixteenth with its stem up carries a flag out past
/// the notehead; the comma keeps `BREATH_GAP` clear of the flag's ink, and the
/// spacing leaves room for both before the next note, at normal and at
/// squeezed spacing alike.
#[test]
fn a_breath_mark_keeps_clear_of_a_flag() {
    const BREATH_GAP: f32 = 0.5;
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut squeezed = options();
    squeezed.spacing.quarter = 0.5;
    squeezed.spacing.minimum = 0.5;
    // A narrow line holds two bars at their ink floors, with no stretch to
    // loosen them.
    squeezed.page.margins.right = 60.0;
    for value in [NoteValue::Eighth, NoteValue::Sixteenth] {
        let bar = |number: u32, step: Step| {
            let mut chord = Chord::single(Pitch::new(step, 0, 4), Duration::new(value));
            chord.articulations = vec![Articulation::BreathMark(BreathShape::Comma)];
            let events = vec![
                Event::Chord(chord),
                Event::Chord(Chord::single(
                    Pitch::new(Step::G, 0, 4),
                    Duration::new(NoteValue::Quarter),
                )),
                Event::Rest(Rest::new(Duration::new(NoteValue::Half))),
            ];
            let mut measure = treble_measure(TimeSignature::new(4, 4), events);
            measure.number = number;
            measure
        };
        // One bar per pitch, with the last pitch repeated.
        let steps = [Step::F, Step::G, Step::A, Step::G];
        let mut score = Score {
            parts: vec![part(
                steps
                    .iter()
                    .zip(1..)
                    .map(|(&step, number)| bar(number, step))
                    .collect(),
            )],
            ..Score::default()
        };
        score.assign_ids();
        for (label, options) in [("loose", options()), ("tight", squeezed.clone())] {
            let layout = engrave(&score, &font, &NominalText, &options);
            let systems = &layout.pages[0].systems;
            for (measure, step) in steps.iter().enumerate() {
                let chord = chord_at(&score, 0, measure, 0, 0);
                let next = chord_at(&score, 0, measure, 0, 1);
                let staff = systems
                    .iter()
                    .map(|system| &system.staves[0])
                    .find(|staff| {
                        !marks_of(staff, MarkRole::Notehead, chord.notes[0].id).is_empty()
                    })
                    .unwrap();
                let comma = bounds(following_marks(staff, chord.id)[0], &metrics);
                let flags: Vec<_> = staff
                    .measures
                    .iter()
                    .flat_map(|measure| measure.marks.iter())
                    .filter(|mark| {
                        mark.role() == MarkRole::Flag
                            && mark.source.is_some_and(|source| source.id == chord.id)
                    })
                    .collect();
                assert_eq!(flags.len(), 1, "{value:?} on {step:?} has one flag");
                let flag = bounds(flags[0], &metrics);
                assert!(
                    comma.left >= flag.right + BREATH_GAP - 1e-3,
                    "{value:?} on {step:?}, {label}: the comma starts {} after the flag",
                    comma.left - flag.right
                );
                let next_left = bounds(
                    marks_of(staff, MarkRole::Notehead, next.notes[0].id)[0],
                    &metrics,
                )
                .left;
                assert!(
                    comma.right <= next_left - BREATH_GAP + 1e-3,
                    "{value:?} on {step:?}, {label}: the comma ends {} before the next note",
                    next_left - comma.right
                );
            }
        }
    }
}

/// Eight commas to the bar, every second note sharpened, squeezed so that the
/// ink floors rather than the durations set the spacing: each comma keeps
/// `BREATH_GAP` clear of its note and of the next note, its sharp included.
#[test]
fn a_breath_mark_keeps_clear_in_tight_spacing() {
    const BREATH_GAP: f32 = 0.5;
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let bar = |number: u32| {
        let events = (0..8)
            .map(|index| {
                let mut chord =
                    Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Eighth));
                if index % 2 == 1 {
                    chord.notes[0].accidental = Some(Accidental::Sharp);
                }
                chord.articulations = vec![Articulation::BreathMark(BreathShape::Comma)];
                Event::Chord(chord)
            })
            .collect();
        let mut measure = treble_measure(TimeSignature::new(4, 4), events);
        measure.number = number;
        measure
    };
    let mut score = Score {
        parts: vec![part((1..=4).map(bar).collect())],
        ..Score::default()
    };
    score.assign_ids();
    let mut options = options();
    options.spacing.quarter = 0.5;
    options.spacing.minimum = 0.5;
    // A narrow line holds two bars at their ink floors, with no stretch to
    // loosen them.
    options.page.margins.right = 60.0;
    let layout = engrave(&score, &font, &NominalText, &options);
    let systems = &layout.pages[0].systems;

    let head_width = metrics.width("noteheadBlack");
    let mut checked = 0;
    for measure in 0..4 {
        for event in 0..7 {
            let chord = chord_at(&score, 0, measure, 0, event);
            let next = chord_at(&score, 0, measure, 0, event + 1);
            let staff = systems
                .iter()
                .map(|system| &system.staves[0])
                .find(|staff| !marks_of(staff, MarkRole::Notehead, chord.notes[0].id).is_empty())
                .unwrap();
            let right = notehead_position(staff, chord.notes[0].id).x + head_width;
            let next_left = marks_of(staff, MarkRole::Accidental, next.notes[0].id)
                .into_iter()
                .chain(marks_of(staff, MarkRole::Notehead, next.notes[0].id))
                .map(|mark| bounds(mark, &metrics).left)
                .fold(f32::MAX, f32::min);
            let marks = following_marks(staff, chord.id);
            assert_eq!(marks.len(), 1);
            let ink = bounds(marks[0], &metrics);
            assert!(
                ink.left >= right + BREATH_GAP - 1e-3,
                "bar {measure} note {event}: the comma starts {} after the note's edge",
                ink.left - right
            );
            assert!(
                ink.right <= next_left - BREATH_GAP + 1e-3,
                "bar {measure} note {event}: the comma ends {} before the next note's ink",
                next_left - ink.right
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 28);
}

#[test]
fn a_breath_mark_on_the_last_note_stands_before_the_barline() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = breath_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let last = chord_at(&score, 0, 0, 0, 3);
    let right = notehead_position(staff, last.notes[0].id).x + metrics.width("noteheadBlack");
    let barline_left = marks_of(
        staff,
        MarkRole::Barline,
        staff_of(&score, 0, 0).measures[0].id,
    )
    .iter()
    .map(|mark| bounds(mark, &metrics).left)
    .fold(f32::MAX, f32::min);
    let marks = following_marks(staff, last.id);
    assert_eq!(marks.len(), 1);
    assert_eq!(glyph_name(marks[0]), "breathMarkTick");
    let ink = bounds(marks[0], &metrics);
    assert!(
        ink.left > right && ink.right < barline_left,
        "the tick spans {}..{} between {right} and the barline {barline_left}",
        ink.left,
        ink.right
    );
}

#[test]
fn a_caesura_crosses_the_top_line() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = breath_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = following_marks(staff, chord_at(&score, 0, 0, 0, 1).id);
    assert_eq!(marks.len(), 1);
    assert_eq!(glyph_name(marks[0]), "caesura");
    let ink = bounds(marks[0], &metrics);
    assert!(
        ink.top < staff.top && ink.bottom > staff.top,
        "the caesura spans {}..{} and misses the top line {}",
        ink.top,
        ink.bottom,
        staff.top
    );
    assert!(
        (ink.bottom - (staff.top + 1.0)).abs() < 1e-3,
        "the caesura's ink bottom is {}, not a space under the top line {}",
        ink.bottom,
        staff.top
    );
}

#[test]
fn every_breath_glyph_is_in_the_font() {
    let font = font_or_skip!();
    let shapes = [
        Articulation::BreathMark(BreathShape::Comma),
        Articulation::BreathMark(BreathShape::Tick),
        Articulation::BreathMark(BreathShape::UpBow),
        Articulation::BreathMark(BreathShape::Salzedo),
        Articulation::Caesura(CaesuraShape::Normal),
        Articulation::Caesura(CaesuraShape::Thick),
        Articulation::Caesura(CaesuraShape::Short),
        Articulation::Caesura(CaesuraShape::Curved),
        Articulation::Caesura(CaesuraShape::Single),
    ];
    for shape in shapes {
        let name = shape.glyph_name(true);
        assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
    }
}

/// Two half-note bars: C4 to C5 in a straight line, then C5 to the next bar's
/// E4 in another, and E4 to A flat 4 in a wavy one that arrives behind its
/// accidental.
fn glissando_score() -> Score {
    let first = treble_measure(
        TimeSignature::new(2, 2),
        vec![
            note(Step::C, 4, NoteValue::Half),
            note(Step::C, 5, NoteValue::Half),
        ],
    );
    let mut flat = Chord::single(Pitch::new(Step::A, -1, 4), Duration::new(NoteValue::Half));
    flat.notes[0].accidental = Some(Accidental::Flat);
    let mut second = Measure::new(2);
    second.right_barline = Barline::Final;
    let mut voice = Voice::new(2);
    voice.events = vec![note(Step::E, 4, NoteValue::Half), Event::Chord(flat)];
    second.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second])],
        ..Score::default()
    };
    let straight = SpannerKind::Glissando {
        line: GlissandoLine::Straight,
    };
    span(&mut score, straight, (0, 0, 0, 0), (0, 0, 0, 1));
    span(&mut score, straight, (0, 0, 0, 1), (0, 1, 0, 0));
    span(
        &mut score,
        SpannerKind::Glissando {
            line: GlissandoLine::Wavy,
        },
        (0, 1, 0, 0),
        (0, 1, 0, 1),
    );
    score
}

#[test]
fn glissandi_engrave_as_expected() {
    let font = font_or_skip!();
    check("glissandi", &glissando_score(), &font);
}

/// The lines drawn for one glissando, which belong to the staff rather than to
/// a measure.
fn glissando_marks(staff: &StaffLayout, id: Id) -> Vec<&Mark> {
    staff
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Glissando && mark.source == Some(Source::new(id)))
        .collect()
}

/// How far a glissando's line stands from the notehead (or accidental) it
/// joins, which the reference engraver measures as 8 EVPU.
const GLISSANDO_GAP: f32 = 0.33;

#[test]
fn a_glissando_runs_from_head_to_head() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = glissando_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let start = notehead_position(staff, chord_at(&score, 0, 0, 0, 0).notes[0].id);
    let end = notehead_position(staff, chord_at(&score, 0, 0, 0, 1).notes[0].id);
    let marks = glissando_marks(staff, score.parts[0].spanners[0].id);
    assert_eq!(marks.len(), 1);
    let MarkKind::Line(line) = &marks[0].kind else {
        panic!("a straight glissando is a line");
    };
    let head_width = metrics.width("noteheadHalf");
    assert!(
        (line.from.x - (start.x + head_width + GLISSANDO_GAP)).abs() < 1e-3
            && (line.to.x - (end.x - GLISSANDO_GAP)).abs() < 1e-3,
        "the line spans {}..{}, not a gap outside the heads at {}..{}",
        line.from.x,
        line.to.x,
        start.x + head_width,
        end.x
    );
    assert!(
        (line.from.y - start.y).abs() < 1e-3 && (line.to.y - end.y).abs() < 1e-3,
        "the line runs {} to {}, not between the head centres {} and {}",
        line.from.y,
        line.to.y,
        start.y,
        end.y
    );
}

#[test]
fn a_glissando_stops_short_of_the_accidental() {
    let font = font_or_skip!();
    let score = glissando_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let target = chord_at(&score, 0, 1, 0, 1).notes[0].id;
    let flat = marks_of(staff, MarkRole::Accidental, target);
    assert_eq!(flat.len(), 1);
    let MarkKind::Glyph(flat) = &flat[0].kind else {
        panic!("an accidental is a glyph");
    };
    let marks = glissando_marks(staff, score.parts[0].spanners[2].id);
    assert_eq!(marks.len(), 1);
    let MarkKind::Path(wave) = &marks[0].kind else {
        panic!("a wavy glissando is a path");
    };
    let Some(PathCommand::LineTo(last)) = wave.path.commands.last() else {
        panic!("a wave is a polyline");
    };
    assert!(
        (last.x - (flat.position.x - GLISSANDO_GAP)).abs() < 1e-3,
        "the wave ends at {}, not a gap before the accidental at {}",
        last.x,
        flat.position.x
    );
    assert!(
        (last.y - flat.position.y).abs() < 1e-3,
        "the wave ends at height {}, not the note's {}",
        last.y,
        flat.position.y
    );
}

#[test]
fn a_glissando_into_the_next_bar_crosses_the_barline() {
    let font = font_or_skip!();
    let score = glissando_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let start = notehead_position(staff, chord_at(&score, 0, 0, 0, 1).notes[0].id);
    let end = notehead_position(staff, chord_at(&score, 0, 1, 0, 0).notes[0].id);
    let marks = glissando_marks(staff, score.parts[0].spanners[1].id);
    assert_eq!(marks.len(), 1);
    let MarkKind::Line(line) = &marks[0].kind else {
        panic!("a straight glissando is a line");
    };
    assert!(
        line.from.x > start.x && line.to.x < end.x && line.to.y > line.from.y,
        "the line runs {:?} to {:?}, not down from the C5 at {start:?} to the E4 at {end:?}",
        line.from,
        line.to
    );
}

#[test]
fn a_glissando_over_a_system_break_is_drawn_half_way_on_each() {
    let font = font_or_skip!();
    let mut score = glissando_score();
    for staff in &mut score.parts[0].staves {
        staff.measures[1].system_break = Some(Break::System);
    }
    let layout = engrave(&score, &font, &NominalText, &options());
    let systems = &layout.pages[0].systems;
    assert_eq!(systems.len(), 2);

    // C5 down to E4 is five steps, two and a half spaces: half of it on each.
    let id = score.parts[0].spanners[1].id;
    let line = |system: usize| {
        let marks = glissando_marks(&systems[system].staves[0], id);
        assert_eq!(marks.len(), 1, "system {system}");
        match &marks[0].kind {
            MarkKind::Line(line) => (line.from, line.to),
            _ => panic!("a straight glissando is a line"),
        }
    };
    let start = notehead_position(
        &systems[0].staves[0],
        chord_at(&score, 0, 0, 0, 1).notes[0].id,
    );
    let end = notehead_position(
        &systems[1].staves[0],
        chord_at(&score, 0, 1, 0, 0).notes[0].id,
    );
    let (from, to) = line(0);
    assert!((from.y - start.y).abs() < 1e-3 && (to.y - start.y - 1.25).abs() < 1e-3);
    assert!(to.x > from.x);
    let (from, to) = line(1);
    // Right behind the clef there is no room for as much of a slant.
    let run = to.x - from.x;
    assert!((to.y - end.y).abs() < 1e-3 && (end.y - from.y - run.min(1.25)).abs() < 1e-3);
    assert!(from.x < to.x && to.x < end.x);
    let clef = systems[1].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.marks)
        .find(|mark| mark.role() == MarkRole::Clef)
        .expect("the system prints its clef");
    let metrics = Metrics::new(&font, &NominalText);
    assert!(from.x > otofu_engrave::hit::bounds(clef, &metrics).right);
}

#[test]
fn a_glissando_between_staves_and_a_broken_line_are_drawn() {
    let font = font_or_skip!();
    let mut score = glissando_score();
    let lower = score.parts[0].staves[0].clone();
    score.parts[0].staves.push(lower);
    score.parts[0].spanners.clear();
    let mut ids = Vec::new();
    for measure in &mut score.parts[0].staves[1].measures {
        measure.id = Id::UNASSIGNED;
        for event in measure
            .voices
            .iter_mut()
            .flat_map(|voice| &mut voice.events)
        {
            if let Event::Chord(chord) = event {
                chord.id = Id::UNASSIGNED;
                chord.notes[0].id = Id::UNASSIGNED;
            }
        }
    }
    score.parts[0].staves[1].id = Id::UNASSIGNED;
    for (line, to) in [
        (GlissandoLine::Straight, (1, 0, 0, 1)),
        (GlissandoLine::Dashed, (0, 0, 0, 1)),
        (GlissandoLine::Dotted, (0, 0, 0, 1)),
    ] {
        span(
            &mut score,
            SpannerKind::Glissando { line },
            (0, 0, 0, 0),
            to,
        );
        ids.push(score.parts[0].spanners.last().expect("just added").id);
    }
    let layout = engrave(&score, &font, &NominalText, &options());
    let staves = &layout.pages[0].systems[0].staves;

    let across = glissando_marks(&staves[0], ids[0]);
    let end = notehead_position(&staves[1], chord_at(&score, 1, 0, 0, 1).notes[0].id);
    let [MarkKind::Line(line)] = across
        .iter()
        .map(|mark| mark.kind.clone())
        .collect::<Vec<_>>()[..]
    else {
        panic!("one line between the staves, got {across:?}");
    };
    assert!((line.to.y - end.y).abs() < 1e-3);

    let dashes = glissando_marks(&staves[0], ids[1]).len();
    let dots = glissando_marks(&staves[0], ids[2]).len();
    assert!(dashes > 3 && dots > dashes, "{dashes} dashes, {dots} dots");
}

/// Three bars of four quarters: a segno with no side, a coda placed above, and
/// in the third bar a dynamic on the first beat and words on the third.
fn segno_coda_score() -> Score {
    let direction = |kind: DirectionKind, placement: Option<Placement>| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let bar = |number: u32, directions: Vec<(usize, Direction)>| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        for beat in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
            chord.directions = directions
                .iter()
                .filter(|(at, _)| *at == beat)
                .map(|(_, direction)| direction.clone())
                .collect();
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        measure
    };
    let mut first = bar(1, vec![(0, direction(DirectionKind::Segno, None))]);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::C_MAJOR);
    first.attributes.time = Some(TimeSignature::new(4, 4));
    let second = bar(
        2,
        vec![(0, direction(DirectionKind::Coda, Some(Placement::Above)))],
    );
    let mut third = bar(
        3,
        vec![
            (0, direction(DirectionKind::Dynamic("p".into()), None)),
            (
                2,
                direction(
                    DirectionKind::Words {
                        text: "D.S. al Coda".into(),
                        italic: false,
                        bold: false,
                        size: None,
                    },
                    None,
                ),
            ),
        ],
    );
    third.right_barline = Barline::Final;
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    }
}

#[test]
fn segno_and_coda_engrave_as_expected() {
    let font = font_or_skip!();
    check("segno_coda", &segno_coda_score(), &font);
}

/// The marks a staff holds that a direction drew, in layout order.
fn direction_marks_of(staff: &StaffLayout) -> Vec<&Mark> {
    staff
        .marks
        .iter()
        .chain(staff.measures.iter().flat_map(|measure| &measure.marks))
        .filter(|mark| mark.role() == MarkRole::Direction)
        .collect()
}

#[test]
fn a_segno_goes_above_the_staff_by_default() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = segno_coda_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let signs: Vec<&Mark> = direction_marks_of(staff)
        .into_iter()
        .filter(|mark| matches!(&mark.kind, MarkKind::Glyph(g) if g.glyph == "segno" || g.glyph == "coda"))
        .collect();
    assert_eq!(signs.len(), 2);
    for sign in signs {
        let ink = bounds(sign, &metrics);
        assert!(
            ink.bottom < staff.top,
            "the {} ends at {}, not above the top line {}",
            glyph_name(sign),
            ink.bottom,
            staff.top
        );
    }
}

#[test]
fn a_segno_shares_the_row_baseline_with_words() {
    let font = font_or_skip!();
    let score = segno_coda_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = direction_marks_of(staff);
    let segno = marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.glyph == "segno" => Some(glyph.position.y),
            _ => None,
        })
        .expect("the segno was not drawn");
    let words = marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) => Some(text.position.y),
            _ => None,
        })
        .expect("the words were not drawn");
    assert!(
        (segno - words).abs() < 1e-3,
        "the segno stands on {segno}, not on the words' baseline {words}"
    );
}

#[test]
fn key_changes_engrave_as_expected() {
    let font = font_or_skip!();
    check("key_changes", &key_change_score(), &font);
}

#[test]
fn a_key_naming_its_own_accidentals_engraves_as_expected() {
    let font = font_or_skip!();
    check("custom_key", &custom_key_score(), &font);
}

#[test]
fn hidden_signatures_engrave_as_expected() {
    let font = font_or_skip!();
    let mut score = hidden_signatures_score();
    check("hidden_signatures", &score, &font);

    // Which bar each signature mark is drawn for, since the golden dump alone
    // does not say that the missing ones are the hidden ones.
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let drawn = |role: MarkRole, number: usize| {
        let id = score.parts[0].staves[0].measures[number].id;
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.role() == role && mark.source == Some(Source::new(id)))
            .count()
    };
    for bar in [0, 2] {
        assert_eq!(drawn(MarkRole::KeySignature, bar), 0, "bar {bar}");
        assert_eq!(drawn(MarkRole::TimeSignature, bar), 0, "bar {bar}");
    }
    assert_eq!(drawn(MarkRole::KeySignature, 1), 0);
    assert!(drawn(MarkRole::TimeSignature, 1) > 0);
}

#[test]
fn unpitched_notes_engrave_as_expected() {
    let font = font_or_skip!();
    check("percussion", &percussion_score(), &font);
}

/// A shaped head is drawn as itself, and the chord is measured by it.
#[test]
fn a_shaped_head_is_drawn_and_measured_as_itself() {
    let font = font_or_skip!();
    let text = NominalText;

    let layout = engrave(&percussion_score(), &font, &text, &options());
    let heads: Vec<&str> = layout.pages[0].systems[0].staves[0].measures[0]
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => Some(glyph.glyph),
            _ => None,
        })
        .collect();
    assert_eq!(
        heads,
        vec![
            "noteheadXBlack",
            "noteheadBlack",
            "noteheadDiamondBlack",
            "noteheadPlusBlack",
        ]
    );
}

/// The percussion clef does not move a drum: its line comes from a treble
/// reading whatever clef the staff carries.
#[test]
fn a_drum_sits_where_a_treble_reading_puts_it() {
    let font = font_or_skip!();
    let text = NominalText;

    let heads = |score: &Score| -> Vec<f32> {
        let layout = engrave(score, &font, &text, &options());
        layout.pages[0].systems[0].staves[0].measures[0]
            .marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                    Some(glyph.position.y)
                }
                _ => None,
            })
            .collect()
    };

    let mut treble = percussion_score();
    treble.parts[0].staves[0].measures[0].attributes.clef = Some(Clef::TREBLE);
    assert_eq!(
        heads(&percussion_score()),
        heads(&treble),
        "the clef moved the drums"
    );
}

#[test]
fn metres_engrave_as_expected() {
    let font = font_or_skip!();
    check("metres", &metre_score(), &font);
}

/// One part of an orchestral score, engraved on its own.
///
/// The score is not copied: the same measures are engraved with fewer of them
/// shown, so the brackets over parts that are not there draw nothing and the
/// cello is alone on the page.
#[test]
fn an_extracted_part_engraves_as_expected() {
    let font = font_or_skip!();
    let mut score = grouped_score();
    score.assign_ids();
    check_with(
        "extracted_part",
        &score,
        &font,
        &EngraveOptions {
            parts: Parts::Only(vec![score.parts[4].id]),
            ..options()
        },
    );
}

/// A part on its own is headed by its name, at the left margin, so the sheet
/// says whose it is; the name is where it is retyped.
#[test]
fn an_extracted_part_is_headed_with_its_name() {
    let font = font_or_skip!();
    let mut score = grouped_score();
    score.assign_ids();
    score.info.title = Some("Suite".into());
    let cello = score.parts[4].id;
    let options = options();

    let names =
        |layout: &otofu_engrave::layout::Layout| -> Vec<(Source, otofu_engrave::layout::TextMark)> {
            layout.pages[0]
                .marks
                .iter()
                .filter_map(|mark| match (&mark.kind, mark.source) {
                    (MarkKind::Text(text), Some(source)) if text.role == MarkRole::PartName => {
                        Some((source, text.clone()))
                    }
                    _ => None,
                })
                .collect()
        };

    let alone = EngraveOptions {
        parts: Parts::Only(vec![cello]),
        ..options.clone()
    };
    let layout = engrave(&score, &font, &NominalText, &alone);
    let page = &layout.pages[0];
    let found = names(&layout);
    assert_eq!(found.len(), 1, "one part name on the page: {found:?}");
    let (source, name) = &found[0];
    assert_eq!(*source, Source::nth(cello, Part::NAME));
    assert_eq!(name.content, "Violoncello");
    assert_eq!(name.align, TextAlign::Start);
    let left = options.page.margins.left / page.staff_space_mm;
    assert!((name.position.x - left).abs() < 1e-3, "at the left margin");
    let title = page
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::Heading => Some(text.clone()),
            _ => None,
        })
        .expect("the title is drawn");
    assert!(
        (name.position.y - title.position.y).abs() < 1e-3,
        "on the title's baseline"
    );

    let layout = engrave(&score, &font, &NominalText, &options);
    assert!(
        names(&layout).is_empty(),
        "a full score has no part name in its heading"
    );

    score.info.title = None;
    let layout = engrave(&score, &font, &NominalText, &alone);
    let found = names(&layout);
    assert_eq!(found.len(), 1, "an untitled part is still named");
    let first_staff = layout.pages[0].systems[0].staves[0].top;
    assert!(
        found[0].1.position.y < first_staff,
        "the name ({}) should stand above the first staff ({first_staff})",
        found[0].1.position.y
    );

    // The display name wins over the plain one, and its flat is the music
    // glyph rather than a character the text face may lack.
    score.parts[4].name_display = Some("Cello in B\u{266d}\nsolo".into());
    let layout = engrave(&score, &font, &NominalText, &alone);
    let marks = &layout.pages[0].marks;
    let texts: Vec<_> = marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::PartName => Some(text),
            _ => None,
        })
        .collect();
    let contents: Vec<_> = texts.iter().map(|text| text.content.as_str()).collect();
    assert_eq!(
        contents,
        ["Cello in B", " solo"],
        "the plain name is not set"
    );
    let flats: Vec<_> = marks
        .iter()
        .filter(|mark| {
            mark.role() == MarkRole::PartName
                && matches!(&mark.kind, MarkKind::Glyph(glyph) if glyph.glyph == "csymAccidentalFlat")
        })
        .collect();
    assert_eq!(flats.len(), 1, "the flat is a glyph in the heading");
    assert_eq!(flats[0].source, Some(Source::nth(cello, Part::NAME)));
    let MarkKind::Glyph(flat) = &flats[0].kind else {
        unreachable!()
    };
    assert!(
        flat.position.x > texts[0].position.x && flat.position.x < texts[1].position.x,
        "the flat stands between the two runs of the name"
    );
    assert!((flat.position.y - texts[0].position.y).abs() < 1e-3);
}

/// Taken out of a named group, a part is headed by what it is shown as: a
/// part named only by its players' numbers has the group's name first, while
/// one whose display name has letters stands on its own even where its plain
/// name is missing.
#[test]
fn an_extracted_part_is_headed_by_what_it_is_shown_as() {
    let font = font_or_skip!();
    let mut score = grouped_score();
    score.parts[2].name = None;
    score.parts[2].name_display = Some("Violin I".into());
    score.parts[3].name = Some("1 2".into());
    score.groups = vec![PartGroup {
        first: 2,
        end: 4,
        name: Some("Strings".into()),
        ..PartGroup::default()
    }];
    score.assign_ids();
    let heading = |part: usize| -> String {
        let layout = engrave(
            &score,
            &font,
            &NominalText,
            &EngraveOptions {
                parts: Parts::Only(vec![score.parts[part].id]),
                ..options()
            },
        );
        layout.pages[0]
            .marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.role == MarkRole::PartName => {
                    Some(text.content.as_str())
                }
                _ => None,
            })
            .collect()
    };
    assert_eq!(heading(2), "Violin I");
    assert_eq!(heading(3), "Strings 1 2");
}

/// A part name wider than the text block does not push the title out of
/// shape: the name is set smaller, and the title keeps what room is left.
#[test]
fn a_long_part_name_is_fitted_and_leaves_the_title_room() {
    let font = font_or_skip!();
    let mut score = grouped_score();
    score.assign_ids();
    score.info.title = Some("Serenade".into());
    let cello = score.parts[4].id;
    score.parts[4].name_display = Some("Clarinet in B\u{266d} 1 (doubling Bass Clarinet)".into());
    let defaults = EngraveOptions::default();
    let options = EngraveOptions {
        page: PageStyle {
            size: PageSize::A5,
            ..defaults.page
        },
        parts: Parts::Only(vec![cello]),
        ..options()
    };
    let layout = engrave(&score, &font, &NominalText, &options);
    let page = &layout.pages[0];
    let left = options.page.margins.left / page.staff_space_mm;
    let right = (options.page.size.width_mm - options.page.margins.right) / page.staff_space_mm;
    let top = options.page.margins.top / page.staff_space_mm;

    let mut title = None;
    let mut name_end = f32::MIN;
    for mark in &page.marks {
        match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::Heading => {
                assert!(text.size > 0.0, "heading size {}", text.size);
                assert!(text.position.y >= top - 1e-3, "{text:?} above the margin");
                title = Some(text.clone());
            }
            MarkKind::Text(text) if text.role == MarkRole::PartName => {
                assert!(text.size > 0.0, "name size {}", text.size);
                assert!(text.position.y >= top - 1e-3, "{text:?} above the margin");
                let wide = NominalText.width(&text.content, false, false) * text.size;
                name_end = name_end.max(text.position.x + wide);
            }
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::PartName => {
                assert!(glyph.scale > 0.0, "name glyph scale {}", glyph.scale);
                assert!(glyph.position.y >= top - 1e-3, "{glyph:?} above the margin");
            }
            _ => {}
        }
    }
    let title = title.expect("the title is drawn");
    let wide = NominalText.width(&title.content, false, false) * title.size;
    let box_left = title.position.x - 0.5 * wide;
    let box_right = title.position.x + 0.5 * wide;
    assert!(
        box_left >= left - 1e-3 && box_right <= right + 1e-3,
        "the title ({box_left}..{box_right}) lies within {left}..{right}"
    );
    assert!(name_end > left, "premise: the name is drawn");
    assert!(
        name_end <= box_left + 1e-3,
        "the name ends at {name_end}, left of the title's box at {box_left}"
    );
}

/// A part that rests while the rest of the score plays gathers those bars once
/// it is on its own.
///
/// This is what extraction is for, and the multi-measure rest was written
/// against it: nothing is gathered unless every staff being engraved rests, so
/// the full score shows the cello's bars one by one and the extracted part
/// shows one rest with a count over it.
#[test]
fn an_extracted_part_gathers_the_bars_it_rests_through() {
    let font = font_or_skip!();
    let text = NominalText;

    let playing = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::G, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let resting = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };

    let mut flute: Vec<Measure> = (1..=4).map(playing).collect();
    flute[0].attributes.clef = Some(Clef::TREBLE);
    flute[0].attributes.key = Some(Key::C_MAJOR);
    flute[0].attributes.time = Some(TimeSignature::new(4, 4));
    let mut cello: Vec<Measure> = (1..=4).map(resting).collect();
    cello[0].attributes.clef = Some(Clef::BASS);
    cello[0].attributes.key = Some(Key::C_MAJOR);
    cello[0].attributes.time = Some(TimeSignature::new(4, 4));

    let mut score = Score {
        parts: vec![
            Part {
                name: Some("Flute".into()),
                staves: vec![Staff::new(flute)],
                ..Part::default()
            },
            Part {
                name: Some("Violoncello".into()),
                staves: vec![Staff::new(cello)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();

    let bars = |parts: Parts| {
        let options = EngraveOptions { parts, ..options() };
        let layout = engrave(&score, &font, &text, &options);
        layout.pages[0].systems[0].staves[0].measures.len()
    };

    assert_eq!(bars(Parts::All), 4, "the flute is playing through all four");
    assert_eq!(
        bars(Parts::Only(vec![score.parts[1].id])),
        1,
        "the cello's four silent bars are one rest on its own part"
    );
}

/// A grand staff whose tie leaves the upper staff and lands on the lower one,
/// which is what a hand crossing writes.
fn cross_staff_tie_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.key = Some(Key::C_MAJOR);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 4, NoteValue::Half));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    voice.events.push(note(Step::C, 4, NoteValue::Half));
    lower.voices.push(voice);

    let mut score = Score {
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Tie, (0, 0, 0, 0), (1, 0, 0, 1));
    score
}

/// Every tie drawn anywhere in a layout, as its first and last path points.
fn tie_extents(layout: &Layout) -> Vec<(Point, Point)> {
    let mut found = Vec::new();
    for page in &layout.pages {
        for system in &page.systems {
            for mark in system.marks() {
                let MarkKind::Path(path) = &mark.kind else {
                    continue;
                };
                if path.role != MarkRole::Tie {
                    continue;
                }
                let points: Vec<Point> = path
                    .path
                    .commands
                    .iter()
                    .filter_map(|command| match command {
                        PathCommand::MoveTo(point) | PathCommand::LineTo(point) => Some(*point),
                        PathCommand::QuadTo { to, .. } | PathCommand::CubicTo { to, .. } => {
                            Some(*to)
                        }
                        PathCommand::Close => None,
                    })
                    .collect();
                if let (Some(first), Some(last)) = (points.first(), points.iter().last()) {
                    found.push((*first, *last));
                }
            }
        }
    }
    found
}

/// Every tie of a layout: the system it is drawn on, its spanner, and whether
/// it arches below its notes.
fn tie_arches(layout: &Layout) -> Vec<(usize, Id, bool)> {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .enumerate()
        .flat_map(|(system, drawn)| {
            drawn.marks().filter_map(move |mark| {
                let MarkKind::Path(path) = &mark.kind else {
                    return None;
                };
                if path.role != MarkRole::Tie {
                    return None;
                }
                let [
                    PathCommand::MoveTo(from),
                    PathCommand::CubicTo { control1, .. },
                    ..,
                ] = path.path.commands.as_slice()
                else {
                    return None;
                };
                Some((system, mark.source?.id, control1.y > from.y))
            })
        })
        .collect()
}

/// One chord under stems pointing down and its repeat, tied note for note.
fn tied_chords_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for _ in 0..2 {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Half));
        chord.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);
    let mut score = Score {
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    score.assign_ids();
    for index in 0..2 {
        let from = chord_at(&score, 0, 0, 0, 0).notes[index].id;
        let to = chord_at(&score, 0, 0, 0, 1).notes[index].id;
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, from, to));
    }
    score.assign_ids();
    score
}

/// The side a score gives a tie wins over the stem's, one tie at a time: the
/// ties of one chord may part.
#[test]
fn a_tie_takes_the_side_it_is_given() {
    let font = font_or_skip!();
    let mut score = tied_chords_score();
    let ids: Vec<Id> = score.parts[0].spanners.iter().map(|tie| tie.id).collect();
    let sides = |score: &Score| {
        let layout = engrave(score, &font, &NominalText, &options());
        let mut arches = tie_arches(&layout);
        arches.sort_by_key(|&(_, id, _)| ids.iter().position(|&tie| tie == id));
        arches
            .iter()
            .map(|&(_, _, below)| below)
            .collect::<Vec<_>>()
    };

    assert_eq!(sides(&score), [false, false], "the stems point down");
    score.parts[0].spanners[0].placement = Some(Placement::Below);
    assert_eq!(sides(&score), [true, false]);
    score.parts[0].spanners[1].placement = Some(Placement::Below);
    assert_eq!(sides(&score), [true, true]);
    score.parts[0].spanners[0].placement = Some(Placement::Above);
    assert_eq!(sides(&score), [false, true]);
}

/// Each of the two stubs a system break leaves of a tie takes the given side.
#[test]
fn a_tie_over_a_break_keeps_its_side_on_both_systems() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(2);
    let measures = &mut score.parts[0].staves[0].measures;
    for measure in measures.iter_mut() {
        measure.voices[0].events = vec![
            note(Step::D, 5, NoteValue::Half),
            note(Step::D, 5, NoteValue::Half),
        ];
    }
    measures[1].system_break = Some(Break::System);
    span(&mut score, SpannerKind::Tie, (0, 0, 0, 1), (0, 1, 0, 0));
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let sides = |score: &Score| {
        let layout = engrave(score, &font, &NominalText, &opts);
        tie_arches(&layout)
            .iter()
            .map(|&(system, _, below)| (system, below))
            .collect::<Vec<_>>()
    };

    assert_eq!(sides(&score), [(0, false), (1, false)]);
    score.parts[0].spanners[0].placement = Some(Placement::Below);
    assert_eq!(sides(&score), [(0, true), (1, true)]);
}

/// Between two staves the gap settles only a tie left to the engraver, whatever
/// its stems say.
#[test]
fn a_tie_between_staves_bends_into_the_gap_unless_it_is_given_a_side() {
    let font = font_or_skip!();
    let mut score = cross_staff_tie_score();
    // Raised an octave, the upper note's stem points down and asks for a curve
    // above, where the gap asks for one below.
    for staff in &mut score.parts[0].staves {
        for event in &mut staff.measures[0].voices[0].events {
            if let Event::Chord(chord) = event {
                chord.notes[0].placement = NotePlacement::Pitched(Pitch::new(Step::C, 0, 5));
            }
        }
    }
    let below = |score: &Score| {
        let layout = engrave(score, &font, &NominalText, &options());
        tie_arches(&layout)
            .iter()
            .map(|&(_, _, below)| below)
            .collect::<Vec<_>>()
    };

    assert_eq!(below(&score), [true]);
    score.parts[0].spanners[0].placement = Some(Placement::Above);
    assert_eq!(below(&score), [false]);
}

/// A tie between two staves of one part is one curve, not a stub on each staff.
///
/// Ends used to be paired within a staff, so neither end of this tie ever saw
/// its partner: each was taken for a curve carrying on to another system and
/// drawn as a stub towards the page edge, pointing at nothing.
#[test]
fn a_tie_between_two_staves_is_drawn_as_one_curve() {
    let font = font_or_skip!();
    let layout = engrave(&cross_staff_tie_score(), &font, &NominalText, &options());

    let ties = tie_extents(&layout);
    assert_eq!(ties.len(), 1, "expected one curve, got {}", ties.len());

    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);
    let (from, to) = ties[0];
    assert!(
        from.y < lower.top && to.y > upper.top + 4.0,
        "the curve does not reach from the upper staff to the lower one:          {from:?} to {to:?}, staves at {} and {}",
        upper.top,
        lower.top
    );
}

/// A tie between two notes set at the minimum distance is still drawn, and
/// long enough to see.
///
/// Spacing used to keep only the plain column gap between two neighbouring
/// notes, which is exactly what the tie's two end gaps take back, so the tie
/// had no length and was dropped.
#[test]
fn a_tie_between_notes_at_minimum_spacing_keeps_a_visible_length() {
    let font = font_or_skip!();
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    // Quarter notes carry no flag to push the next note away, so the plain
    // column gap is all that separates the tied pair.
    for step in [Step::F, Step::E, Step::E, Step::D] {
        voice.events.push(note(step, 4, NoteValue::Quarter));
    }
    measure.voices.push(voice);
    let mut score = Score {
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Tie, (0, 0, 0, 1), (0, 0, 0, 2));

    for clearance in [
        otofu_engrave::Clearance::PerStaff,
        otofu_engrave::Clearance::AllStaves,
    ] {
        let mut options = options();
        // A curve this tight puts every step at its ink floor, and the bar
        // is left unjustified so nothing stretches it back out.
        options.spacing.quarter = 0.5;
        options.spacing.minimum = 0.5;
        options.page.margins.right = 190.0;
        options.spacing.clearance = clearance;
        let layout = engrave(&score, &font, &NominalText, &options);
        let ties = tie_extents(&layout);
        assert_eq!(ties.len(), 1, "{clearance:?}: tie dropped");
        let width = ties_width(&layout);
        assert!(
            width >= 1.0 - 1e-3,
            "{clearance:?}: tie is {width} sp long, expected at least 1"
        );
    }
}

/// How far the first tie drawn in a layout reaches horizontally.
fn ties_width(layout: &Layout) -> f32 {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| system.marks())
        .find_map(|mark| match &mark.kind {
            MarkKind::Path(path) if path.role == MarkRole::Tie => {
                let xs = path
                    .path
                    .commands
                    .iter()
                    .filter_map(|command| match command {
                        PathCommand::MoveTo(point) | PathCommand::LineTo(point) => Some(point.x),
                        PathCommand::QuadTo { to, .. } | PathCommand::CubicTo { to, .. } => {
                            Some(to.x)
                        }
                        PathCommand::Close => None,
                    });
                let (low, high) = xs.fold((f32::MAX, f32::MIN), |(low, high), x| {
                    (low.min(x), high.max(x))
                });
                Some(high - low)
            }
            _ => None,
        })
        .unwrap_or(0.0)
}

#[test]
fn slurs_engrave_as_expected() {
    let font = font_or_skip!();
    check("slurs", &slur_score(), &font);
}

#[test]
fn colliding_voices_engrave_as_expected() {
    let font = font_or_skip!();
    check("voice_collision", &colliding_voice_score(), &font);
}

#[test]
fn crossed_voices_engrave_as_expected() {
    let font = font_or_skip!();
    check("voice_collision_crossed", &crossed_voice_score(), &font);
}

/// Two single-note voices of a bar, the first stem-up and the second
/// stem-down, sounding together on the first beat. Returns the left edges of
/// the two noteheads, the higher one first (the left one first on a unison),
/// and the x of the up-stem and of the down-stem.
fn two_voice_collision(
    font: &SmuflFont,
    upper: (Step, NoteValue),
    lower: (Step, NoteValue),
) -> ([f32; 2], [f32; 2]) {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    let mut up = Voice::new(1);
    up.events.push(note(upper.0, 5, upper.1));
    let mut down = Voice::new(2);
    down.events.push(note(lower.0, 5, lower.1));
    measure.voices.push(up);
    measure.voices.push(down);
    let score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    let layout = engrave(&score, font, &NominalText, &options());
    let marks: Vec<&Mark> = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .collect();
    let mut heads: Vec<(f32, f32)> = marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                Some((glyph.position.y, glyph.position.x))
            }
            _ => None,
        })
        .collect();
    heads.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    assert_eq!(heads.len(), 2, "each voice draws one notehead");
    let mut up_stem = None;
    let mut down_stem = None;
    for mark in &marks {
        if let MarkKind::Line(line) = &mark.kind
            && line.role == MarkRole::Stem
        {
            if line.to.y < line.from.y {
                up_stem = Some(line.from.x);
            } else {
                down_stem = Some(line.from.x);
            }
        }
    }
    (
        [heads[0].1, heads[1].1],
        [
            up_stem.expect("the first voice draws an up-stem"),
            down_stem.expect("the second voice draws a down-stem"),
        ],
    )
}

/// Finale keeps the stem-up chord on the column and stands the stem-down
/// chord of a second a head less a stem to its right, so that the stems
/// coincide in the middle.
#[test]
fn an_uncrossed_second_puts_the_lower_voice_right_with_the_stems_together() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let width = metrics.width("noteheadBlack");
    let ([up_head, down_head], [up_stem, down_stem]) = two_voice_collision(
        &font,
        (Step::E, NoteValue::Quarter),
        (Step::D, NoteValue::Quarter),
    );
    let stem = metrics.stem;
    assert!(
        (down_head - up_head - (width - stem)).abs() < 1e-3,
        "heads {up_head} and {down_head} are not a head less a stem apart"
    );
    assert!(
        (down_stem - up_stem).abs() < 1e-3,
        "the stems at {up_stem} and {down_stem} should coincide"
    );
}

/// With the voices crossed the higher note, whose stem points down, stands to
/// the left: 1.00 staff spaces in Finale against 1.21 uncrossed.
#[test]
fn a_crossed_second_puts_the_higher_voice_left() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let width = metrics.width("noteheadBlack");
    // The first voice is the lower one here, so the heads come back higher
    // first: the stem-down voice's, then the stem-up voice's.
    let ([down_head, up_head], [up_stem, down_stem]) = two_voice_collision(
        &font,
        (Step::D, NoteValue::Quarter),
        (Step::E, NoteValue::Quarter),
    );
    let stem = metrics.stem;
    assert!(
        (up_head - down_head - (width - stem - 0.21)).abs() < 1e-3,
        "heads {down_head} and {up_head} are not a crossed second apart"
    );
    assert!(
        down_stem < down_head + stem && up_stem > up_head + width - 2.0 * stem,
        "the stems should point away from each other: {down_stem} and {up_stem}"
    );
}

/// A quarter against a half on one pitch: the quarter, stem up, keeps the
/// column and the half stands 0.29 sp further right than a second would put
/// it, with the two stems side by side between the heads.
#[test]
fn an_unlike_unison_puts_the_stem_down_head_right_with_a_gap() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let width = metrics.width("noteheadBlack");
    let ([up_head, down_head], [up_stem, down_stem]) = two_voice_collision(
        &font,
        (Step::C, NoteValue::Quarter),
        (Step::C, NoteValue::Half),
    );
    let stem = metrics.stem;
    assert!(
        (down_head - up_head - (width - stem + 0.29)).abs() < 1e-3,
        "heads {up_head} and {down_head} are not an unlike unison apart"
    );
    assert!(
        (down_stem - up_stem - 0.29).abs() < 1e-3,
        "the stems at {up_stem} and {down_stem} are not 0.29 apart"
    );
}

/// A bar of two voices, a stem-up chord over a stem-down one, sounding
/// together on the first beat, engraved.
fn engraved_collision(font: &SmuflFont, upper: Chord, lower: Chord) -> Layout {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    let mut up = Voice::new(1);
    up.events.push(Event::Chord(upper));
    let mut down = Voice::new(2);
    down.events.push(Event::Chord(lower));
    measure.voices.push(up);
    measure.voices.push(down);
    let score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    engrave(&score, font, &NominalText, &options())
}

fn all_marks(layout: &Layout) -> Vec<&Mark> {
    layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .collect()
}

/// A grace and a rolled chord's bracket stand left of both voices' heads,
/// including the head of the other voice that stepped left of the column
/// (crossed voices) and the chord's own when it stepped right (a second).
#[test]
fn graces_and_arpeggios_clear_the_other_voices_heads() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let quarter = Duration::new(NoteValue::Quarter);
    for (name, upper, lower, decorate_upper) in [
        ("an uncrossed second", Step::E, Step::D, false),
        ("a crossed second", Step::D, Step::E, true),
    ] {
        let mut up = Chord::single(Pitch::new(upper, 0, 5), quarter);
        let mut down = Chord::single(Pitch::new(lower, 0, 5), quarter);
        let decorated = if decorate_upper { &mut up } else { &mut down };
        decorated
            .graces
            .push(Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth));
        decorated.arpeggio = Some(Arpeggio::Together);
        let layout = engraved_collision(&font, up, down);
        let marks = all_marks(&layout);

        let leftmost_head = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph)
                    if glyph.role == MarkRole::Notehead && glyph.scale == 1.0 =>
                {
                    Some(glyph.position.x)
                }
                _ => None,
            })
            .fold(f32::INFINITY, f32::min);
        let grace_right = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead && glyph.scale < 1.0 => {
                    Some(glyph.position.x + metrics.width(glyph.glyph) * glyph.scale)
                }
                _ => None,
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let arpeggio_right = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Arpeggio => {
                    Some(line.from.x.max(line.to.x))
                }
                _ => None,
            })
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            grace_right.is_finite() && grace_right <= leftmost_head,
            "{name}: the grace ends at {grace_right}, past the head at {leftmost_head}"
        );
        assert!(
            arpeggio_right.is_finite() && arpeggio_right <= leftmost_head,
            "{name}: the bracket ends at {arpeggio_right}, past the head at {leftmost_head}"
        );
    }
}

/// Dots of a chord left on the column stand past the heads of the voice that
/// stepped right beside it, and line up with that voice's own.
#[test]
fn dots_clear_a_voice_that_stepped_right() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let dotted = Duration::dotted(NoteValue::Quarter, 1);
    for (name, lower_dotted) in [("both dotted", true), ("only the upper", false)] {
        let up = Chord::single(Pitch::new(Step::E, 0, 5), dotted);
        let down = Chord::single(
            Pitch::new(Step::D, 0, 5),
            if lower_dotted {
                dotted
            } else {
                Duration::new(NoteValue::Quarter)
            },
        );
        let layout = engraved_collision(&font, up, down);
        let marks = all_marks(&layout);
        let head_right = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                    Some(glyph.position.x + metrics.width(glyph.glyph))
                }
                _ => None,
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let dots: Vec<f32> = marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::AugmentationDot => {
                    Some(glyph.position.x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(dots.len(), if lower_dotted { 2 } else { 1 }, "{name}");
        for x in &dots {
            assert!(
                *x >= head_right,
                "{name}: a dot at {x} sits on a head ending at {head_right}"
            );
            assert!(
                (*x - dots[0]).abs() < 1e-3,
                "{name}: the dots should line up, at {x} and {}",
                dots[0]
            );
        }
    }
}

/// Systems whose notes hang far below the staff, on a page with little room,
/// so that measuring a page by its ink rather than by its staff lines costs it
/// a system.
fn deep_score() -> Score {
    let mut measures = Vec::new();
    for number in 1..=24u32 {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        let mut voice = Voice::new(1);
        // Five ledger lines below the staff, on every note.
        for _ in 0..4 {
            voice.events.push(note(Step::C, 3, NoteValue::Quarter));
        }
        measure.voices.push(voice);
        measures.push(measure);
    }
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// A page with only a narrow band left for music, so that one system more or
/// less is the whole difference.
fn narrow_options() -> EngraveOptions {
    let mut options = options();
    options.page.margins.bottom = 203.0;
    // Pinned to factor 1: this fixture is about vertical shrink losing a
    // system, not about horizontal compression changing how many systems
    // the score needs in the first place.
    options.system.least_stretch = 1.0;
    options
}

/// The lowest line any page draws.
///
/// Lines only: a stem or a ledger line is exactly as long as it says, where a
/// glyph would have to be measured against a font this test cannot reach.
fn lowest_line(layout: &Layout) -> Vec<f32> {
    layout
        .pages
        .iter()
        .map(|page| {
            page.systems
                .iter()
                .flat_map(|system| system.marks())
                .filter_map(|mark| match &mark.kind {
                    MarkKind::Line(line) => Some(line.from.y.max(line.to.y)),
                    _ => None,
                })
                .fold(f32::MIN, f32::max)
        })
        .collect()
}

#[test]
fn a_page_measured_by_its_ink_shrinks_rather_than_losing_a_system() {
    let font = font_or_skip!();
    let score = deep_score();
    // Packing would let the page take its last system by closing gaps, with no
    // shrink at all; this test is about the shrink, so nothing closes.
    let mut options = narrow_options();
    no_packing(&mut options);

    let mut loose = options.clone();
    loose.page.overflow = Overflow::Allow;
    let spilling = engrave(&score, &font, &NominalText, &loose);
    let fitted = engrave(&score, &font, &NominalText, &options);

    // Left to itself the last system's ledger lines run past the foot.
    let loose_foot =
        (loose.page.size.height_mm - loose.page.margins.bottom) / spilling.pages[0].staff_space_mm;
    assert!(lowest_line(&spilling).iter().any(|low| *low > loose_foot));

    // Shrinking is what buys the room back, and no page is lost to it.
    assert!(fitted.pages[0].staff_space_mm < spilling.pages[0].staff_space_mm);
    assert_eq!(fitted.pages.len(), spilling.pages.len());

    let foot = (options.page.size.height_mm - options.page.margins.bottom)
        / fitted.pages[0].staff_space_mm;
    for (index, low) in lowest_line(&fitted).iter().enumerate() {
        assert!(*low <= foot, "page {index} reaches {low}, past {foot}");
    }
}

/// Ten single-staff parts with no groups, so every gap between them is
/// `part_gap`; a full heading and a tempo mark over the top staff push the
/// title block past `staff_room`'s no-ink guess, which is what makes the
/// correction pass run.
fn tall_system_score() -> Score {
    let mut parts = Vec::new();
    for index in 0..10 {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Whole));
        if index == 0 {
            chord.directions.push(Direction {
                kind: DirectionKind::Words {
                    text: "Andante".into(),
                    italic: true,
                    bold: false,
                    size: None,
                },
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            });
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        parts.push(part(vec![measure]));
    }
    Score {
        info: full_heading(),
        parts,
        ..Score::default()
    }
}

/// The bottom line of a page's last system's last staff.
fn last_staff_bottom(page: &otofu_engrave::layout::PageLayout) -> f32 {
    let staff_span = (staffpos::STAFF_LINES - 1) as f32;
    page.systems
        .last()
        .and_then(|system| system.staves.last())
        .map(|staff| staff.top + staff_span)
        .expect("a page holds at least one system")
}

/// Where a page's text block ends, measured from the top of the page.
fn text_block_bottom(options: &EngraveOptions, space_mm: f32) -> f32 {
    (options.page.size.height_mm - options.page.margins.bottom) / space_mm
}

#[test]
fn tall_system_closes_gaps() {
    let font = font_or_skip!();
    let mut score = tall_system_score();
    score.assign_ids();

    // Ten single-staff parts with no groups: a natural span of
    // 4 * 10 + 9 * 12 = 148 sp. At 2.0 mm on A4 the printable body is
    // 257 / 2.0 = 128.5 sp, and the full heading (title, subtitle, composer)
    // takes about 16.8 of it with no ink above the first staff assumed,
    // leaving a room of about 111.7 sp: too little for the natural span, but
    // well clear of the floored span of 4 * 10 + 9 * 6.5 = 98.5 sp, so
    // closing the gaps is enough on its own, even after the correction pass
    // accounts for the tempo mark's real ink.
    let mut opts = options();
    opts.staff.space_mm = 2.0;
    check_with("tall_system_closes_gaps", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(layout.pages[0].staff_space_mm, opts.staff.space_mm);
    assert_eq!(layout.pages.len(), 1, "expected one system per page");
    assert_eq!(layout.pages[0].systems.len(), 1);

    let bottom = text_block_bottom(&opts, layout.pages[0].staff_space_mm);
    for (index, page) in layout.pages.iter().enumerate() {
        let low = last_staff_bottom(page);
        assert!(
            low <= bottom + 0.01,
            "page {index}'s last staff line reaches {low}, past {bottom}"
        );
    }

    // The gap between two of these staves closed by a partial factor, rather
    // than staying at its set value (no compression happened) or bottoming
    // out at the floor (compression alone was not enough).
    let staves = &layout.pages[0].systems[0].staves;
    let staff_span = (staffpos::STAFF_LINES - 1) as f32;
    let gap = staves[1].top - staves[0].top - staff_span;
    let part_gap = opts.system.part_gap;
    assert!(
        gap > opts.system.least_gaps.part && gap < part_gap,
        "gap {gap} is not a partial compression of part_gap {part_gap}"
    );

    // Left to itself — the opt-out this fit does not touch — the same system
    // runs off the page, which is the premise the fit above corrects.
    let mut loose = opts.clone();
    loose.page.overflow = Overflow::Allow;
    let spilling = engrave(&score, &font, &NominalText, &loose);
    assert!(
        last_staff_bottom(&spilling.pages[0])
            > text_block_bottom(&loose, spilling.pages[0].staff_space_mm),
        "premise: the system overflows without the fit"
    );
}

/// Twenty-four staves in four families — woodwinds, brass, a two-staff harp
/// paired with a single-staff instrument, and strings — so every kind of
/// inter-staff gap (`staff_gap`, `part_gap`, `group_gap`) appears in one
/// system. A full heading and a tempo mark over the top staff, as in
/// `tall_system_score`, drive the correction pass.
fn wide_system_score() -> Score {
    let single_staff_part = || {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.key = Some(Key::C_MAJOR);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Whole));
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(chord));
        measure.voices.push(voice);
        part(vec![measure])
    };

    let mut parts: Vec<Part> = (0..23).map(|_| single_staff_part()).collect();
    // The harp: one part with two staves, at index 12, the second in bass
    // clef so the pair reads as one grand staff.
    let bass_staff = parts[12].staves[0].clone();
    parts[12].staves.push(bass_staff);
    parts[12].staves[1].measures[0].attributes.clef = Some(Clef::BASS);

    if let Event::Chord(chord) = &mut parts[0].staves[0].measures[0].voices[0].events[0] {
        chord.directions.push(Direction {
            kind: DirectionKind::Words {
                text: "Andante".into(),
                italic: true,
                bold: false,
                size: None,
            },
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        });
    }

    Score {
        info: full_heading(),
        parts,
        groups: vec![
            PartGroup {
                first: 0,
                end: 6,
                symbol: GroupSymbol::Bracket,
                name: Some("Woodwinds".into()),
                abbreviation: Some("Ww.".into()),
                ..PartGroup::default()
            },
            PartGroup {
                first: 6,
                end: 12,
                symbol: GroupSymbol::Bracket,
                name: Some("Brass".into()),
                abbreviation: Some("Brs.".into()),
                ..PartGroup::default()
            },
            // The harp's grand staff and the single staff beside it, one
            // family, so the boundary between them is a `part_gap` and the
            // boundary within the grand staff is a `staff_gap`.
            PartGroup {
                first: 12,
                end: 14,
                symbol: GroupSymbol::Bracket,
                name: Some("Keyboard".into()),
                abbreviation: Some("Kbd.".into()),
                ..PartGroup::default()
            },
            PartGroup {
                first: 14,
                end: 23,
                symbol: GroupSymbol::Bracket,
                name: Some("Strings".into()),
                abbreviation: Some("Str.".into()),
                ..PartGroup::default()
            },
        ],
        ..Score::default()
    }
}

#[test]
fn tall_system_scales_staff() {
    let font = font_or_skip!();
    let mut score = wide_system_score();
    score.assign_ids();

    // 24 staves: 1 staff_gap (within the grand staff) + 19 part_gap (within
    // the four families) + 3 group_gap (between them) =
    // 9.5 + 19*12 + 3*15 = 282.5 sp of gaps, for a natural span of
    // 4*24 + 282.5 = 378.5 sp. At the default 1.75 mm the printable body is
    // 257 / 1.75 = 146.9 sp, and even the floored span (1 staff floor of 4.5,
    // 19 part floors of 6.5 and 3 group floors of 7.7 = 151.1 sp of gaps, so
    // 4*24 + 151.1 = 247.1 sp) is far past what the heading leaves (about
    // 130 sp): closing the gaps cannot be enough on its own, so the whole
    // staff scales down.
    let opts = options();
    check_with("tall_system_scales_staff", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    assert!(
        layout.pages[0].staff_space_mm < opts.staff.space_mm,
        "staff space {} did not shrink below {}",
        layout.pages[0].staff_space_mm,
        opts.staff.space_mm
    );

    let bottom = text_block_bottom(&opts, layout.pages[0].staff_space_mm);
    for (index, page) in layout.pages.iter().enumerate() {
        let low = last_staff_bottom(page);
        assert!(
            low <= bottom + 0.01,
            "page {index}'s last staff line reaches {low}, past {bottom}"
        );
    }
}

#[test]
fn tall_system_still_overruns_under_the_opt_out() {
    let font = font_or_skip!();
    let mut score = wide_system_score();
    score.assign_ids();

    // `Overflow::Allow` (`--no-shrink`) is a full opt-out: neither the gap
    // compression nor the staff scaling runs, and the system is drawn at the
    // caller's own staff size, running off the page exactly as it did before
    // this fit existed.
    let mut loose = options();
    loose.page.overflow = Overflow::Allow;
    let spilling = engrave(&score, &font, &NominalText, &loose);

    assert_eq!(spilling.pages[0].staff_space_mm, loose.staff.space_mm);
    assert!(
        last_staff_bottom(&spilling.pages[0])
            > text_block_bottom(&loose, spilling.pages[0].staff_space_mm),
        "premise: the system overflows without the fit"
    );
}

/// Twelve single-staff parts, no groups, no heading, `COUNT` bars of whole
/// notes as in `hide_empty_score`. The last six parts play only in bar 1 and
/// rest afterward, so a system that leaves bar 1 behind hides them under
/// `HideEmptyStaves::Always`, sized so the resulting 6-staff systems are
/// short enough, once packed to the floor, to share a page.
fn pairs_short_systems_score() -> Score {
    const COUNT: u32 = 24;

    let sounding = |number: u32, first: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(Step::C, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let resting = |number: u32, first: bool| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.key = Some(Key::C_MAJOR);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == COUNT {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };

    let full: Vec<Measure> = (1..=COUNT).map(|n| sounding(n, n == 1)).collect();
    let thins_after_bar_1: Vec<Measure> = (1..=COUNT)
        .map(|n| {
            if n == 1 {
                sounding(n, true)
            } else {
                resting(n, false)
            }
        })
        .collect();

    let parts: Vec<Part> = (0..12)
        .map(|index| Part {
            source_id: format!("P{}", index + 1),
            staves: vec![Staff::new(if index < 6 {
                full.clone()
            } else {
                thins_after_bar_1.clone()
            })],
            ..Part::default()
        })
        .collect();

    let mut score = Score {
        info: ScoreInfo::default(),
        parts,
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A page whose next system does not fit at the score's own gaps closes its
/// own systems' gaps further, down to the style's floors, to take it. Here the
/// score also has a system taller than the page, which the tall fit closes up
/// first, so the page closes from the fit's already narrower gaps.
#[test]
fn a_page_closes_up_to_take_a_shorter_system() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.hide_empty = HideEmptyStaves::Always;
    // Pinned to factor 1: the calibration below is against natural-width
    // breaking, and this fixture is about vertical gap closing, not about
    // horizontal compression changing how the score breaks in the first
    // place.
    opts.system.least_stretch = 1.0;
    let score = pairs_short_systems_score();

    // A4 at 1.75 mm gives a printable body of about 257 / 1.75 = 146.9 sp.
    // The full 12-staff system has a natural span of 4*12 + 11*12 = 180 sp,
    // over that room, so the tall fit runs; the floored span
    // 4*12 + 11*6.5 = 119.5 sp is well clear of it, so closing the gaps is
    // enough on its own and the staff is not shrunk (measured: the score's
    // `part_gap` of 12 sp closes to about 8.99 sp between two staves, a
    // factor of about 0.75). A 6-staff system is then about
    // 4*6 + 5*8.99 = 68.9 sp at that gap: two of them plus the 13 sp system
    // gap is about 150.8 sp, past the room, so they do not share a page
    // without packing. Measured: packing them closes the gap between two
    // staves a little further, to about 8.49 sp, and the 13 sp system gap
    // to about 12.29 sp — both well short of their floors (6.5 and 7.7 sp):
    // this pair needs only a small further squeeze, not the floors.
    check_with("tall_score_pairs_short_systems", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(
        layout.pages.len(),
        2,
        "expected the two short systems to share a page"
    );
    assert_eq!(layout.pages[0].systems.len(), 1);
    assert_eq!(
        layout.pages[0].systems[0].staves.len(),
        12,
        "the first system always shows every staff"
    );
    assert_eq!(
        layout.pages[1].systems.len(),
        2,
        "the second page packs the two short systems"
    );
    for system in &layout.pages[1].systems {
        assert_eq!(
            system.staves.len(),
            6,
            "the empty parts are hidden once bar 1 is behind them"
        );
    }
    for page in &layout.pages {
        assert_eq!(
            page.staff_space_mm, opts.staff.space_mm,
            "closing the gaps is enough on its own; the staff is not shrunk"
        );
    }

    let bottom = text_block_bottom(&opts, layout.pages[0].staff_space_mm);
    for (index, page) in layout.pages.iter().enumerate() {
        let low = last_staff_bottom(page);
        assert!(
            low <= bottom + 0.01,
            "page {index}'s last staff line reaches {low}, past {bottom}"
        );
    }

    let staff_span = (staffpos::STAFF_LINES - 1) as f32;
    let gap_of = |system: &SystemLayout| system.staves[1].top - system.staves[0].top - staff_span;
    let page1_gap = gap_of(&layout.pages[0].systems[0]);
    let page2_gap = gap_of(&layout.pages[1].systems[0]);
    assert!(
        page2_gap < page1_gap,
        "page 2's gap {page2_gap} should be closer than page 1's {page1_gap}"
    );
    assert!(
        page2_gap >= opts.system.least_gaps.part - 1e-3,
        "page 2's gap {page2_gap} fell below the floor"
    );

    // Premise: with hiding off, every system keeps its full 12 staves, and a
    // full system's floored span alone leaves no room for a second one.
    let mut never = opts.clone();
    never.system.hide_empty = HideEmptyStaves::Never;
    let unpaired = engrave(&score, &font, &NominalText, &never);
    assert_eq!(
        unpaired.pages.len(),
        3,
        "premise: nothing is short enough to pair"
    );
    for page in &unpaired.pages {
        assert_eq!(page.systems.len(), 1);
    }

    // Premise: the opt-out this fit does not touch runs no fit and so packs
    // nothing either.
    let mut loose = opts.clone();
    loose.page.overflow = Overflow::Allow;
    let spilling = engrave(&score, &font, &NominalText, &loose);
    assert_eq!(spilling.pages.len(), 3, "premise: no fit means no packing");
}

/// Sets each gap's floor to the gap itself, so no page can close anything up:
/// for a test whose subject is not packing.
fn no_packing(options: &mut EngraveOptions) {
    let system = &mut options.system;
    system.least_gaps = GapFloors {
        staff: system.staff_gap,
        part: system.part_gap,
        group: system.group_gap,
        system: system.gap,
    };
}

/// A score whose systems fit the page one by one still packs to save a page:
/// the gaps close, down to their floors, and no staff is made smaller.
#[test]
fn a_page_closes_up_to_save_a_page_in_a_score_that_fits() {
    let font = font_or_skip!();
    let mut score = grand_staff_score();
    score.parts[0].staves[0].measures[1].system_break = Some(Break::System);

    // A grand staff is 4 + 9.5 + 4 = 17.5 sp tall at the default gaps and
    // 4 + 4.5 + 4 = 12.5 sp at their floors. A page 40 sp tall takes one such
    // system, not two with the 13 sp system gap (48 sp), but two at the floors
    // (2 * 12.5 + 7.7 = 32.7 sp).
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    let room = 40.0;
    opts.page.size.height_mm =
        opts.page.margins.top + opts.page.margins.bottom + room * opts.staff.space_mm;

    let staff_span = (staffpos::STAFF_LINES - 1) as f32;
    let mut loose = opts.clone();
    no_packing(&mut loose);
    let open = engrave(&score, &font, &NominalText, &loose);
    assert_eq!(open.pages.len(), 2, "premise: nothing closes, two pages");
    assert_eq!(open.pages[0].staff_space_mm, opts.staff.space_mm);

    let layout = engrave(&score, &font, &NominalText, &opts);
    assert_eq!(layout.pages.len(), 1, "closing up should save the page");
    assert_eq!(layout.pages[0].staff_space_mm, opts.staff.space_mm);
    let systems = &layout.pages[0].systems;
    assert_eq!(systems.len(), 2);

    let floors = &opts.system.least_gaps;
    for (index, system) in systems.iter().enumerate() {
        let staff_gap = system.staves[1].top - system.staves[0].top - staff_span;
        assert!(
            staff_gap >= floors.staff - 1e-3,
            "system {index}'s staff gap {staff_gap} fell below its floor"
        );
    }
    let system_gap = systems[1].staves[0].top - (systems[0].staves[1].top + staff_span);
    assert!(
        system_gap >= floors.system - 1e-3,
        "the system gap {system_gap} fell below its floor"
    );

    let low = last_staff_bottom(&layout.pages[0]);
    let bottom = text_block_bottom(&opts, layout.pages[0].staff_space_mm);
    assert!(
        low <= bottom + 0.01,
        "the last staff line reaches {low}, past {bottom}"
    );
}

#[test]
fn engraving_is_deterministic() {
    let font = font_or_skip!();
    let score = mixed_score();
    assert_eq!(
        engrave(&score, &font, &NominalText, &options()),
        engrave(&score, &font, &NominalText, &options())
    );
}

#[test]
fn an_empty_score_produces_no_systems() {
    let font = font_or_skip!();
    let layout = engrave(&Score::new(), &font, &NominalText, &options());
    assert!(layout.pages.iter().all(|page| page.systems.is_empty()));
}

/// A pickup bar is as wide as its music, not as wide as its metre.
///
/// Only the right hand plays the anacrusis; the left rests through it. The
/// resting staff must not claim the width of a full bar, which is what a
/// duration that answers the metre would do if it were allowed to set a column.
#[test]
fn a_staff_resting_through_a_pickup_does_not_widen_it() {
    let font = font_or_skip!();
    let text = NominalText;

    let pickup = |lower: Event| {
        let staff_of = |event: Event| {
            let mut first = Measure::new(1);
            first.attributes.time = Some(TimeSignature::new(4, 4));
            let mut voice = Voice::new(1);
            voice.events.push(event);
            first.voices.push(voice);

            let mut second = Measure::new(2);
            let mut voice = Voice::new(1);
            for _ in 0..4 {
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(Step::G, 0, 4),
                    Duration::new(NoteValue::Quarter),
                )));
            }
            second.voices.push(voice);
            Staff::new(vec![first, second])
        };
        let upper = staff_of(Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::Quarter),
        )));
        let mut lower_staff = staff_of(lower);
        lower_staff.measures[0].attributes.clef = Some(Clef::BASS);
        Score {
            parts: vec![Part {
                staves: vec![upper, lower_staff],
                ..Part::default()
            }],
            ..Score::default()
        }
    };

    let width = |score: &Score| {
        let layout = engrave(score, &font, &text, &options());
        let measure = &layout.pages[0].systems[0].staves[0].measures[0];
        measure.right - measure.left
    };

    let quarter = width(&pickup(Event::Rest(Rest::new(Duration::new(
        NoteValue::Quarter,
    )))));
    let whole_bar = width(&pickup(Event::Rest(Rest::new(Duration::Measure))));
    assert!(
        (quarter - whole_bar).abs() < 0.01,
        "the resting staff widened the pickup: {quarter} against {whole_bar}"
    );
}

/// A bar with nothing written in it occupies a bar, the same as a bar of rest.
///
/// Both reach the metre fallback, and what they stand for is the same length
/// of time; the rest is merely the one that prints something. Before this, an
/// empty bar reached the fallback with nothing to place at the start of it, so
/// it got one column, spanned nothing and came out as two barlines side by
/// side — which is what a score being started is made of.
#[test]
fn an_empty_measure_takes_as_much_room_as_a_silent_one() {
    let font = font_or_skip!();
    let text = NominalText;

    let score_of = |voices: Vec<Voice>| {
        let mut first = Measure::new(1);
        first.attributes.time = Some(TimeSignature::new(4, 4));
        first.voices = voices;

        let mut second = Measure::new(2);
        let mut voice = Voice::new(1);
        for _ in 0..4 {
            voice.events.push(Event::Chord(Chord::single(
                Pitch::new(Step::G, 0, 4),
                Duration::new(NoteValue::Quarter),
            )));
        }
        second.voices.push(voice);
        Score {
            parts: vec![Part {
                staves: vec![Staff::new(vec![first, second])],
                ..Part::default()
            }],
            ..Score::default()
        }
    };

    let width = |score: &Score| {
        let layout = engrave(score, &font, &text, &options());
        let measure = &layout.pages[0].systems[0].staves[0].measures[0];
        measure.right - measure.left
    };

    let mut resting = Voice::new(1);
    resting
        .events
        .push(Event::Rest(Rest::new(Duration::Measure)));
    let silent = width(&score_of(vec![resting]));
    let empty = width(&score_of(Vec::new()));
    assert!(
        (empty - silent).abs() < 0.01,
        "an empty bar and a rest asked for different room: {empty} against {silent}"
    );
    assert!(empty > 0.0, "an empty bar collapsed to nothing: {empty}");
}

/// A clef printed part-way through a measure, on a piano's lower staff.
///
/// A second voice starts after the change on a beat the change's own voice
/// never reaches, which is what proves the change is read by the staff as a
/// whole rather than only by the voice that carries it. The second measure
/// states no clef of its own, so it has to inherit the one the change left in
/// force rather than reprinting the bar's original opening clef.
fn mid_measure_clef_score() -> Score {
    let mut upper_first = Measure::new(1);
    upper_first.attributes.clef = Some(Clef::TREBLE);
    upper_first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    voice.events.push(note(Step::F, 5, NoteValue::Quarter));
    upper_first.voices.push(voice);

    let mut upper_second = Measure::new(2);
    upper_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::G, 5, NoteValue::Quarter));
    voice.events.push(note(Step::F, 5, NoteValue::Quarter));
    voice.events.push(note(Step::E, 5, NoteValue::Quarter));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    upper_second.voices.push(voice);

    let mut lower_first = Measure::new(1);
    lower_first.attributes.clef = Some(Clef::BASS);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 3, NoteValue::Quarter));
    let mut changed = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    changed.clef_change = Some(Clef::TREBLE);
    voice.events.push(Event::Chord(changed));
    lower_first.voices.push(voice);

    let mut second_voice = Voice::new(2);
    second_voice
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Half))));
    second_voice
        .events
        .push(note(Step::G, 4, NoteValue::Quarter));
    second_voice
        .events
        .push(note(Step::A, 4, NoteValue::Quarter));
    lower_first.voices.push(second_voice);

    let mut lower_second = Measure::new(2);
    lower_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::F, 4, NoteValue::Quarter));
    voice.events.push(note(Step::G, 4, NoteValue::Quarter));
    voice.events.push(note(Step::A, 4, NoteValue::Quarter));
    voice.events.push(note(Step::B, 4, NoteValue::Quarter));
    lower_second.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            abbreviation: None,
            staves: vec![
                Staff::new(vec![upper_first, upper_second]),
                Staff::new(vec![lower_first, lower_second]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// The position of the notehead belonging to one note, wherever on the staff
/// it was drawn.
fn notehead_position(staff: &StaffLayout, note_id: Id) -> Point {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::Notehead
                    && mark.source == Some(Source::new(note_id)) =>
            {
                Some(glyph.position)
            }
            _ => None,
        })
        .expect("the note's head was not drawn")
}

/// The glyph of the notehead belonging to one note, wherever on the staff it
/// was drawn.
fn notehead_glyph(staff: &StaffLayout, note_id: Id) -> &'static str {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::Notehead
                    && mark.source == Some(Source::new(note_id)) =>
            {
                Some(glyph.glyph)
            }
            _ => None,
        })
        .expect("the note's head was not drawn")
}

/// Every `Clef` mark of a staff, in the order it was drawn.
fn clef_marks(staff: &StaffLayout) -> Vec<&Mark> {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| mark.role() == MarkRole::Clef)
        .collect()
}

/// The position of the mark of one role belonging to one id, wherever on the
/// staff it was drawn.
fn glyph_mark_position(staff: &StaffLayout, role: MarkRole, source: Id) -> Point {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == role && mark.source == Some(Source::new(source)) =>
            {
                Some(glyph.position)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {role:?} mark drawn for that id"))
}

#[test]
fn a_mid_measure_clef_engraves_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = mid_measure_clef_score();
    score.assign_ids();
    check("mid_measure_clef", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let lower = &system.staves[1];

    let clef_marks = clef_marks(lower);
    assert_eq!(
        clef_marks.len(),
        2,
        "expected the opening clef and the mid-measure change, got {}",
        clef_marks.len()
    );

    let e4 = chord_at(&score, 1, 0, 0, 1);
    let e4_head = notehead_position(lower, e4.notes[0].id);
    assert_eq!(clef_marks[1].source, Some(Source::new(e4.id)));
    match &clef_marks[1].kind {
        MarkKind::Glyph(glyph) => {
            assert_eq!(glyph.glyph, "gClef");
            assert_eq!(glyph.scale, 0.75);
            // A real clearance check, not just "somewhere to the left": the
            // change's own right edge has to clear the note's head, not
            // merely start before its x.
            assert!(
                glyph.position.x + metrics.width(glyph.glyph) * glyph.scale <= e4_head.x,
                "the change should stand clear of the note it precedes"
            );
        }
        other => panic!("a clef should be drawn as a glyph, got {other:?}"),
    }

    let c3 = chord_at(&score, 1, 0, 0, 0);
    let bass_y = lower.top + staffpos::offset(staffpos::note_position(&Clef::BASS, &c3.notes[0]));
    assert!(
        (notehead_position(lower, c3.notes[0].id).y - bass_y).abs() < 1e-4,
        "the note before the change should still read in the old clef"
    );

    let g4 = chord_at(&score, 1, 0, 1, 1);
    let treble_y =
        lower.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &g4.notes[0]));
    assert!(
        (notehead_position(lower, g4.notes[0].id).y - treble_y).abs() < 1e-4,
        "a later voice should read the change too, from its own onset"
    );

    // Bar 2 states no clef of its own, so its first note reads in whatever
    // the change left in force — checked by y, not only by the absence of a
    // mark, since a mark is also absent if the inheritance silently fell back
    // to the wrong clef.
    let f4 = chord_at(&score, 1, 1, 0, 0);
    let inherited_y =
        lower.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &f4.notes[0]));
    assert!(
        (notehead_position(lower, f4.notes[0].id).y - inherited_y).abs() < 1e-4,
        "the second bar should read in the clef the change left in force"
    );

    let second_bar_clefs = lower.measures[1]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Clef)
        .count();
    assert_eq!(
        second_bar_clefs, 0,
        "the second bar opens in the clef the change left in force, so it prints nothing"
    );
}

/// A piano system opens with a `gClef` on the upper staff and an `fClef` on
/// the lower one, which are not the same width. The two staves still have to
/// start their music at the same x, or notes that sound together at onset 0
/// would fall out of vertical alignment.
#[test]
fn staves_of_a_system_share_one_content_start() {
    let font = font_or_skip!();
    let mut score = mid_measure_clef_score();
    score.assign_ids();

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let upper = &system.staves[0];
    let lower = &system.staves[1];

    let upper_note = chord_at(&score, 0, 0, 0, 0).notes[0].id;
    let lower_note = chord_at(&score, 1, 0, 0, 0).notes[0].id;

    if notehead_glyph(upper, upper_note) == notehead_glyph(lower, lower_note) {
        let upper_x = notehead_position(upper, upper_note).x;
        let lower_x = notehead_position(lower, lower_note).x;
        assert!(
            (upper_x - lower_x).abs() < 1e-4,
            "the first notehead of each staff should share one x, got {upper_x} and {lower_x}"
        );
    } else {
        let upper_x = upper.measures[0].columns[0].x;
        let lower_x = lower.measures[0].columns[0].x;
        assert!(
            (upper_x - lower_x).abs() < 1e-4,
            "the onset-0 column of each staff should share one x, got {upper_x} and {lower_x}"
        );
    }
}

/// A rest carrying a clef change stops a run of silent measures from being
/// gathered into a multi-measure rest, since a gathered rest has nowhere to
/// put the change.
fn interrupted_tacet_score() -> Score {
    let silent = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };

    let mut measures: Vec<Measure> = (1..=3).map(silent).collect();
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(4, 4));
    measures[1].voices[0].events[0] = Event::Rest(Rest {
        clef_change: Some(Clef::BASS),
        ..Rest::new(Duration::Measure)
    });
    measures[2].right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

#[test]
fn a_clef_change_keeps_a_measure_out_of_a_multi_measure_rest() {
    let font = font_or_skip!();
    let mut score = interrupted_tacet_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let measures = &layout.pages[0].systems[0].staves[0].measures;
    assert_eq!(
        measures.len(),
        3,
        "a measure holding a clef change should not be folded into a multi-measure rest"
    );
}

/// A clef change with, at the same onset in a second voice, a chord holding
/// an accidental — proves the change is reserved against every voice sounding
/// there, not only the one that carries it.
fn mid_measure_clef_collision_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::BASS);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 3, NoteValue::Quarter));
    let mut changed = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    changed.clef_change = Some(Clef::TREBLE);
    voice.events.push(Event::Chord(changed));
    voice.events.push(note(Step::G, 4, NoteValue::Half));
    measure.voices.push(voice);

    let mut second = Voice::new(2);
    second
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter))));
    let mut sharped = Chord::single(Pitch::new(Step::F, 1, 4), Duration::new(NoteValue::Quarter));
    sharped.notes[0].accidental = Some(Accidental::Sharp);
    second.events.push(Event::Chord(sharped));
    second
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Half))));
    measure.voices.push(second);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn a_mid_measure_clef_clears_another_voices_accidental() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = mid_measure_clef_collision_score();
    score.assign_ids();

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = clef_marks(staff);
    assert_eq!(
        marks.len(),
        2,
        "expected the opening clef and the mid-measure change"
    );
    let change = match &marks[1].kind {
        MarkKind::Glyph(glyph) => glyph,
        other => panic!("a clef should be drawn as a glyph, got {other:?}"),
    };

    let sharped = chord_at(&score, 0, 0, 1, 1).notes[0].id;
    let accidental = glyph_mark_position(staff, MarkRole::Accidental, sharped);
    assert!(
        change.position.x + metrics.width(change.glyph) * change.scale <= accidental.x,
        "the clef should clear the other voice's accidental at the same onset"
    );
}

/// A clef change on an invisible spacer rest, at an onset no visible event
/// occupies.
fn mid_measure_clef_on_a_spacer_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::BASS);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;

    let mut voice = Voice::new(1);
    for step in [Step::C, Step::D, Step::E, Step::F] {
        voice.events.push(note(step, 4, NoteValue::Quarter));
    }
    measure.voices.push(voice);

    let mut spacer = Voice::new(2);
    spacer
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Eighth))));
    spacer.events.push(Event::Rest(Rest {
        clef_change: Some(Clef::TREBLE),
        ..Rest::spacer(Duration::new(NoteValue::Eighth))
    }));
    spacer
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter))));
    spacer
        .events
        .push(Event::Rest(Rest::spacer(Duration::new(NoteValue::Half))));
    measure.voices.push(spacer);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn a_clef_change_on_a_spacer_rest_stands_inside_the_measure() {
    let font = font_or_skip!();
    let mut score = mid_measure_clef_on_a_spacer_score();
    score.assign_ids();

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let measure = &staff.measures[0];

    let marks = clef_marks(staff);
    assert_eq!(
        marks.len(),
        2,
        "expected the opening clef and the change on the spacer"
    );

    let content_start = measure
        .columns
        .first()
        .expect("the measure should have at least one column")
        .x;
    match &marks[1].kind {
        MarkKind::Glyph(glyph) => {
            assert!(
                glyph.position.x > content_start,
                "a change at an onset no visible event occupies should still stand \
                 inside the measure, not over its prefix or barline"
            );
        }
        other => panic!("a clef should be drawn as a glyph, got {other:?}"),
    }
}

/// Piano, one bar of a written beam whose middle notes are shifted onto the
/// bass staff, followed by a second bar beamed the same way but with every
/// stem forced `Down`.
///
/// The first bar's group has no single direction: the middle four chords sit
/// low enough to belong on the bass staff and are shifted there, so `Reading`
/// draws them against it while the beam stays one gesture reaching across the
/// gap. The second bar settles every stem the same way regardless of the
/// shift, which is what sends it through the unanimous path (`beam::place`)
/// instead of the between-staves one.
fn cross_staff_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.key = Some(Key::C_MAJOR);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let pitches = [
        (Step::C, 5),
        (Step::D, 5),
        (Step::C, 3),
        (Step::D, 3),
        (Step::E, 3),
        (Step::F, 3),
        (Step::E, 5),
        (Step::F, 5),
    ];
    for (index, &(step, octave)) in pitches.iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Eighth),
        );
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            7 => BeamAction::End,
            _ => BeamAction::Continue,
        }];
        if (2..6).contains(&index) {
            chord.staff_shift = 1;
        }
        voice.events.push(Event::Chord(chord));
    }
    upper.voices.push(voice);

    let mut upper_second = Measure::new(2);
    upper_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for (index, &(step, octave)) in pitches.iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Eighth),
        );
        chord.stem = StemDirection::Down;
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            7 => BeamAction::End,
            _ => BeamAction::Continue,
        }];
        // Only one chord of this bar is shifted, which is enough to prove an
        // explicit stem direction overrules the shift on every one of them.
        if index == 3 {
            chord.staff_shift = 1;
        }
        voice.events.push(Event::Chord(chord));
    }
    upper_second.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    lower.voices.push(voice);

    let mut lower_second = Measure::new(2);
    lower_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    lower_second.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![
                Staff::new(vec![upper, upper_second]),
                Staff::new(vec![lower, lower_second]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    }
}

#[test]
fn cross_staff_beams_engrave_as_expected() {
    let font = font_or_skip!();
    // Without assigned ids every event answers to `Id(0)`, which trivially
    // "belongs" to every shifted chord's id list and moves marks that should
    // have stayed home along with the ones that should not.
    let mut score = cross_staff_score();
    score.assign_ids();
    check("cross_staff_beams", &score, &font);
}

/// A beam whose group crosses staves draws its shifted chords on the staff
/// they are shifted to, with one flat beam reaching across the gap and every
/// stem of the group — whichever staff it belongs to — ending on it.
#[test]
fn a_beam_crossing_staves_draws_its_shifted_chords_on_the_other_staff() {
    let font = font_or_skip!();
    let mut score = cross_staff_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);
    let staff_span = (staffpos::STAFF_LINES - 1) as f32;

    // Every id a shifted chord's marks may be sourced by: its own and its
    // note's (each chord here holds a single note).
    let shifted_ids: Vec<Id> = (2..6)
        .flat_map(|index| {
            let chord = chord_at(&score, 0, 0, 0, index);
            [chord.id, chord.notes[0].id]
        })
        .collect();

    // Every mark of a shifted chord left the home staff's first measure for
    // the target staff's, so nothing sourced by one of them remains behind.
    for mark in &upper.measures[0].marks {
        if let Some(source) = mark.source {
            assert!(
                !shifted_ids.contains(&source.id),
                "a shifted chord's {:?} is still on its home staff",
                mark.role()
            );
        }
    }

    let shifted_noteheads: Vec<f32> = lower.measures[0]
        .marks
        .iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph)
                if glyph.role == MarkRole::Notehead
                    && mark
                        .source
                        .is_some_and(|source| shifted_ids.contains(&source.id)) =>
            {
                Some(glyph.position.y)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        shifted_noteheads.len(),
        4,
        "expected the four shifted chords' noteheads on the bass staff"
    );
    // C3-F3 sit inside the bass staff itself, not merely below the treble
    // staff above it, so the check has to bound the range on both sides.
    for y in shifted_noteheads {
        assert!(
            y >= lower.top - 1e-4 && y <= lower.top + staff_span + 1e-4,
            "a shifted notehead at {y} should sit within the lower staff [{}, {}]",
            lower.top,
            lower.top + staff_span
        );
    }

    // The four shifted chords' own stems, and none of their ledger lines: the
    // notes they hold sit inside the bass staff and need none.
    let lower_stems = lower.measures[0]
        .marks
        .iter()
        .filter(|mark| {
            mark.role() == MarkRole::Stem
                && mark
                    .source
                    .is_some_and(|source| shifted_ids.contains(&source.id))
        })
        .count();
    assert_eq!(lower_stems, 4, "expected one stem per shifted chord");
    let lower_ledgers = lower.measures[0]
        .marks
        .iter()
        .filter(|mark| {
            mark.role() == MarkRole::LedgerLine
                && mark
                    .source
                    .is_some_and(|source| shifted_ids.contains(&source.id))
        })
        .count();
    assert_eq!(
        lower_ledgers, 0,
        "C3-F3 sit inside the bass staff, so none of them need a ledger"
    );

    // The group is one gesture: one beam path, sourced by the first chord,
    // which was never shifted and so stays on the staff its voice lives on.
    let first = chord_at(&score, 0, 0, 0, 0).id;
    let beams: Vec<&Mark> = upper.measures[0]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Beam)
        .collect();
    assert_eq!(beams.len(), 1, "expected one beam path for the one level");
    assert_eq!(beams[0].source, Some(Source::new(first)));

    // A flat beam ends every stem, on both staves, at the same y.
    let stem_tips: Vec<f32> = upper.measures[0]
        .marks
        .iter()
        .chain(&lower.measures[0].marks)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Stem => Some(line.to.y),
            _ => None,
        })
        .collect();
    assert_eq!(
        stem_tips.len(),
        8,
        "expected one stem per chord of the group"
    );
    let first_tip = stem_tips[0];
    for tip in &stem_tips {
        assert!(
            (tip - first_tip).abs() < 1e-4,
            "a beam between two staves should be flat: {stem_tips:?}"
        );
    }

    // The second bar forces every stem `Down` explicitly, so the group goes
    // through the unanimous path (`beam::place`) rather than the
    // between-staves one, and every stem — on either staff — points down and
    // ends below the lower staff.
    let bar2_stems: Vec<(f32, f32)> = upper.measures[1]
        .marks
        .iter()
        .chain(&lower.measures[1].marks)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.role == MarkRole::Stem => Some((line.from.y, line.to.y)),
            _ => None,
        })
        .collect();
    assert_eq!(bar2_stems.len(), 8, "expected one stem per chord of bar 2");
    for (from, to) in &bar2_stems {
        assert!(
            to > from,
            "bar 2 forces every stem down explicitly: from {from} to {to}"
        );
        assert!(
            *to > lower.top + staff_span,
            "bar 2's beam should sit below the lower staff, tip {to} vs {}",
            lower.top + staff_span
        );
    }
}

/// A one-staff part with a beamed pair of eighths, the second one carrying
/// `staff_shift`. On a single staff the target is always out of range, so the
/// shift never actually moves anything; only whether the beam direction logic
/// notices the difference is under test.
fn effective_shift_score(shift: i8) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(2, 8));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut first = Chord::single(Pitch::new(Step::A, 0, 4), Duration::new(NoteValue::Eighth));
    first.beams = vec![BeamAction::Begin];
    voice.events.push(Event::Chord(first));
    let mut second = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Eighth));
    second.beams = vec![BeamAction::End];
    second.staff_shift = shift;
    voice.events.push(Event::Chord(second));
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A shift that leaves the part must engrave exactly as no shift at all: the
/// beam direction logic has to read the effective shift `event_readings`
/// worked out, not the chord's raw field, or a shift a single-staff part can
/// never honour would still bend the stems as if it had.
#[test]
fn a_shift_leaving_the_part_engraves_like_no_shift_at_all() {
    let font = font_or_skip!();
    let shifted = dump(&engrave(
        &effective_shift_score(1),
        &font,
        &NominalText,
        &options(),
    ));
    let unshifted = dump(&engrave(
        &effective_shift_score(0),
        &font,
        &NominalText,
        &options(),
    ));
    assert_eq!(
        normalise(&unshifted),
        normalise(&shifted),
        "a shift that leaves the part should not change the beam's geometry"
    );
}

/// A piano part whose upper staff sings while a beamed pair of its chords is
/// shifted down onto the lower staff, pitched low enough that drawing them on
/// the upper staff (their home) would need several ledger lines.
fn lyrics_after_shift_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.key = Some(Key::C_MAJOR);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);

    let mut sung = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    sung.lyrics.push(Lyric {
        number: 1,
        text: "la".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    });
    voice.events.push(Event::Chord(sung));

    // Plain (unbeamed) shifted chords: a beam sourced by a shifted chord
    // stays on the home staff by design (it is one mark for a whole group,
    // which may straddle both staves), which would confuse this test's
    // question of when the *rest* of a shifted chord's marks leave home.
    let mut low1 = Chord::single(Pitch::new(Step::C, 0, 2), Duration::new(NoteValue::Quarter));
    low1.staff_shift = 1;
    voice.events.push(Event::Chord(low1));

    let mut low2 = Chord::single(Pitch::new(Step::D, 0, 2), Duration::new(NoteValue::Quarter));
    low2.staff_shift = 1;
    voice.events.push(Event::Chord(low2));

    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    lower.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// The lyric baseline is set from the staff's ink after a shifted chord has
/// left it, not before: measuring earlier would read the low notes' ledger
/// lines as if they still belonged to the singing staff and push the words
/// far below where the reader's eye actually finds them.
#[test]
fn lyrics_measure_the_staff_after_a_shift_has_moved() {
    let font = font_or_skip!();
    let score = lyrics_after_shift_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);
    let baseline = upper
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::Lyric => Some(text.position.y),
            _ => None,
        })
        .expect("expected a lyric mark on the upper staff");
    assert!(
        baseline < lower.top,
        "the lyric baseline at {baseline} should sit above the lower staff's top at {}; it \
         should not be pushed down by chords a shift has moved off the upper staff",
        lower.top
    );
}

/// A lower-staff chord shifted up onto the upper staff, carrying both a
/// mid-measure clef change and a two-grace run. Not a golden fixture: it
/// exists only to pin where the clef and the grace run's marks land, not the
/// geometry, so no drawlist is pinned for it.
fn shifted_clef_and_grace_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut chord = Chord::single(Pitch::new(Step::E, 0, 3), Duration::new(NoteValue::Whole));
    chord.staff_shift = -1;
    chord.clef_change = Some(Clef::TREBLE);
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::F, 0, 4), NoteValue::Eighth));
    chord
        .graces
        .push(Grace::single(Pitch::new(Step::G, 0, 4), NoteValue::Eighth));
    voice.events.push(Event::Chord(chord));
    lower.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A clef change stays put on the home staff even when the chord it precedes
/// is shifted onto another one, since a clef names the staff, not the chord;
/// the chord's own grace run, having no place on the home staff at all, moves
/// with the rest of the chord.
#[test]
fn a_shifted_chords_clef_stays_home_while_its_graces_move() {
    let font = font_or_skip!();
    let score = shifted_clef_and_grace_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);

    let chord = chord_at(&score, 1, 0, 0, 0);
    let clef_marks: Vec<&Mark> = lower.measures[0]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Clef && mark.source == Some(Source::new(chord.id)))
        .collect();
    assert_eq!(
        clef_marks.len(),
        1,
        "the clef change should stay on the home (lower) staff's measure"
    );
    assert!(
        upper.measures[0].marks.iter().all(|mark| {
            mark.role() != MarkRole::Clef || mark.source != Some(Source::new(chord.id))
        }),
        "the shifted chord's clef must not follow it to the target staff"
    );

    let grace_ids: Vec<Id> = chord
        .graces
        .iter()
        .flat_map(|grace| std::iter::once(grace.id).chain(grace.notes.iter().map(|note| note.id)))
        .collect();
    let grace_marks_on = |staff: &StaffLayout| {
        staff.measures[0]
            .marks
            .iter()
            .filter(|mark| {
                mark.source
                    .is_some_and(|source| grace_ids.contains(&source.id))
            })
            .count()
    };
    assert_eq!(
        grace_marks_on(lower),
        0,
        "none of the grace run's marks should stay on the home staff"
    );
    // Two noteheads, two stems and (at least) one beam level.
    assert!(
        grace_marks_on(upper) >= 5,
        "the grace run's noteheads, stems and beam should all land on the target staff"
    );
}

/// A group of sixteenths, alternating staff by staff, so its stems alternate
/// direction and its secondary beam has to break where a stem crosses to the
/// other side. Not a golden fixture: there is no pinned expectation for the
/// secondary beam's shape yet, only that laying it out does not panic.
fn mixed_cross_staff_sixteenths_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(1, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let pitches = [(Step::C, 5), (Step::C, 3), (Step::D, 5), (Step::D, 3)];
    for (index, &(step, octave)) in pitches.iter().enumerate() {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Sixteenth),
        );
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            3 => BeamAction::End,
            _ => BeamAction::Continue,
        }];
        if index % 2 == 1 {
            chord.staff_shift = 1;
        }
        voice.events.push(Event::Chord(chord));
    }
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.attributes.time = Some(TimeSignature::new(1, 4));
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    lower.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A cross-staff group need not agree on direction pairwise: two consecutive
/// stems on opposite sides of the group is enough to force the between-staves
/// path for every pair of neighbours, not only the group as a whole. This
/// only checks that the layout does not panic; see the reviewer note in the
/// test body for what the secondary beam actually does.
#[test]
fn a_mixed_cross_staff_group_of_sixteenths_does_not_panic() {
    let font = font_or_skip!();
    let score = mixed_cross_staff_sixteenths_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let beams: Vec<&Mark> = system
        .staves
        .iter()
        .flat_map(|staff| &staff.measures[0].marks)
        .filter(|mark| mark.role() == MarkRole::Beam)
        .collect();
    // A sixteenth run has two beam levels; whether the secondary one is drawn
    // as one broken segment or several depends on how `beam::segments` treats
    // a stem that switches staff mid-run, which is not pinned here.
    assert!(
        !beams.is_empty(),
        "expected at least the primary beam level to be drawn"
    );
}

/// One staff: bar 1 four quarters climbing from C6 with an octave line over
/// its middle two chords and a word of instruction over its third, bar 2 four
/// quarters climbing from C2 under a line the other way, bar 3 opening a
/// third line that a long run of padding bars carries onto the next system,
/// where it ends. Bars 1 and 2 are pitched far enough from the staff that
/// displacing them the wrong way, or not at all, is unmistakable; the padding
/// is whole notes, plain enough that the system break falls wherever the
/// layout puts it rather than by design.
fn octave_line_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.key = Some(Key::C_MAJOR);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 6, NoteValue::Quarter));
    voice.events.push(note(Step::D, 6, NoteValue::Quarter));
    let mut e6 = Chord::single(Pitch::new(Step::E, 0, 6), Duration::new(NoteValue::Quarter));
    e6.directions = vec![Direction {
        kind: DirectionKind::Words {
            text: "sopra".into(),
            italic: true,
            bold: false,
            size: None,
        },
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    }];
    voice.events.push(Event::Chord(e6));
    voice.events.push(note(Step::F, 6, NoteValue::Quarter));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 2, NoteValue::Quarter));
    voice.events.push(note(Step::D, 2, NoteValue::Quarter));
    voice.events.push(note(Step::E, 2, NoteValue::Quarter));
    voice.events.push(note(Step::F, 2, NoteValue::Quarter));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::G, 4, NoteValue::Quarter));
    voice.events.push(note(Step::A, 4, NoteValue::Quarter));
    voice.events.push(note(Step::B, 4, NoteValue::Quarter));
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    bar3.voices.push(voice);

    let mut measures = vec![bar1, bar2, bar3];
    for number in 4..=23u32 {
        measures.push(sparse_measure(number, false));
    }
    let mut last = sparse_measure(24, false);
    last.right_barline = Barline::Final;
    measures.push(last);
    let last_index = measures.len() - 1;

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    };
    span(
        &mut score,
        SpannerKind::OctaveLine { octaves: 1 },
        (0, 0, 0, 1),
        (0, 0, 0, 3),
    );
    span(
        &mut score,
        SpannerKind::OctaveLine { octaves: -1 },
        (0, 1, 0, 0),
        (0, 1, 0, 3),
    );
    span(
        &mut score,
        SpannerKind::OctaveLine { octaves: 1 },
        (0, 2, 0, 0),
        (0, last_index, 0, 0),
    );
    score
}

/// The notes an octave line covers move; the ones outside it, and the pitch
/// it is compared against, do not.
#[test]
fn an_octave_line_displaces_the_chords_it_covers() {
    let font = font_or_skip!();
    let score = octave_line_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let c6 = chord_at(&score, 0, 0, 0, 0);
    let treble_c6_y =
        staff.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &c6.notes[0]));
    assert!(
        (notehead_position(staff, c6.notes[0].id).y - treble_c6_y).abs() < 1e-4,
        "the chord before the line starts should not move"
    );

    let d6 = chord_at(&score, 0, 0, 0, 1);
    let d5 = Note::new(Pitch::new(Step::D, 0, 5));
    let treble_d5_y = staff.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &d5));
    assert!(
        (notehead_position(staff, d6.notes[0].id).y - treble_d5_y).abs() < 1e-4,
        "an 8va line (octaves: 1) should draw its notes an octave lower than written"
    );

    let c2 = chord_at(&score, 0, 1, 0, 0);
    let c3 = Note::new(Pitch::new(Step::C, 0, 3));
    let treble_c3_y = staff.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &c3));
    assert!(
        (notehead_position(staff, c2.notes[0].id).y - treble_c3_y).abs() < 1e-4,
        "an 8vb line (octaves: -1) should draw its notes an octave higher than written"
    );
}

/// A piano part with three octave lines, each invalid in a different way: one
/// end lands on the other staff, another on a rest, and the third names two
/// chords of the same staff but no octaves at all. None has a direction to
/// displace in, so all three are dropped rather than guessed at.
fn invalid_octave_line_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(2, 4));
    upper.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.attributes.time = Some(TimeSignature::new(2, 4));
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 3, NoteValue::Quarter));
    voice.events.push(note(Step::D, 3, NoteValue::Quarter));
    lower.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();

    // Built by hand rather than through `span`, which insists on chord ends
    // — the point here is what happens when a spanner does not keep that
    // promise.
    let upper_c5 = chord_at(&score, 0, 0, 0, 0).id;
    let lower_c3 = chord_at(&score, 1, 0, 0, 0).id;
    let lower_d3 = chord_at(&score, 1, 0, 0, 1).id;
    let rest_id = match &score.parts[0].staves[0].measures[0].voices[0].events[1] {
        Event::Rest(rest) => rest.id,
        other => panic!("expected a rest, found {other:?}"),
    };
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        upper_c5,
        lower_c3,
    ));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: -1 },
        upper_c5,
        rest_id,
    ));
    score.parts[0].spanners.push(Spanner::new(
        SpannerKind::OctaveLine { octaves: 0 },
        lower_c3,
        lower_d3,
    ));
    score.assign_ids();
    score
}

/// Neither a line crossing staves, nor one ending on a rest, nor one with
/// `octaves == 0` panics, or displaces the chords it names, or draws
/// anything at all.
#[test]
fn an_octave_line_with_an_invalid_end_is_ignored() {
    let font = font_or_skip!();
    let score = invalid_octave_line_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let c5 = chord_at(&score, 0, 0, 0, 0);
    let treble_c5_y =
        staff.top + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &c5.notes[0]));
    assert!(
        (notehead_position(staff, c5.notes[0].id).y - treble_c5_y).abs() < 1e-4,
        "a line that does not name two chords of one staff should not displace anything"
    );

    let has_octave_line_marks = layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .any(|mark| mark.role() == MarkRole::OctaveLine);
    assert!(
        !has_octave_line_marks,
        "none of these invalid lines should draw anything at all"
    );
}

/// Every mark of an octave line, wherever in the layout it landed.
fn octave_marks(layout: &Layout, spanner: Id) -> Vec<&Mark> {
    layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.source == Some(Source::new(spanner)))
        .collect()
}

#[test]
fn octave_lines_engrave_as_expected() {
    let font = font_or_skip!();
    let mut score = octave_line_score();
    score.assign_ids();
    check("octave_lines", &score, &font);

    // Pinned to factor 1: the fixture needs the third line's system split
    // (opening / wholly inside / resuming) that natural-width breaking gives
    // it.
    let mut opts = options();
    opts.system.least_stretch = 1.0;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let spanners = &score.parts[0].spanners;
    let (eighth_va, eight_vb, carried) = (spanners[0].id, spanners[1].id, spanners[2].id);

    // The sign is the chord's own drawing, and both ends of the same line
    // share one source: a click anywhere on it should select the spanner.
    let signs: Vec<_> = octave_marks(&layout, eighth_va)
        .into_iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) => Some(glyph),
            _ => None,
        })
        .collect();
    assert_eq!(signs.len(), 1, "one sign for a line kept on one system");
    assert_eq!(signs[0].glyph, "ottavaAlta");

    // A hook turns towards the staff: down from a line sitting above it, up
    // from one sitting below.
    let hook = |spanner| {
        octave_marks(&layout, spanner)
            .into_iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.from.x == line.to.x => Some(*line),
                _ => None,
            })
            .next()
            .expect("a line kept on one system ends in a hook")
    };
    let above_hook = hook(eighth_va);
    assert!(
        above_hook.to.y > above_hook.from.y,
        "an 8va's hook, above the staff, should turn down towards it"
    );
    let below_hook = hook(eight_vb);
    assert!(
        below_hook.to.y < below_hook.from.y,
        "an 8vb's hook, below the staff, should turn up towards it"
    );

    // The word stands over bar 1's third chord, which the 8va line also
    // covers; it must clear the line rather than sit on top of it.
    let words: Vec<_> = layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "sopra" => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(words.len(), 1);
    let dash = octave_marks(&layout, eighth_va)
        .into_iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Line(line) if line.from.y == line.to.y => Some(*line),
            _ => None,
        })
        .next()
        .expect("the line between the sign and the hook is drawn as dashes");
    assert!(
        words[0].position.y < dash.from.y,
        "the word should stand clear above the line, not beside or below it"
    );

    // The third line is carried across a forced system break, over a system
    // that holds neither of its ends: the one that opens it prints the sign
    // and runs to the edge with no hook, the one wholly inside it runs plain
    // dashes with neither, and the one that resumes it opens plain and ends
    // in a hook.
    let mut systems_drawing_it: Vec<(bool, bool)> = Vec::new();
    for page in &layout.pages {
        for system in &page.systems {
            let marks: Vec<&Mark> = system
                .marks()
                .filter(|mark| mark.source == Some(Source::new(carried)))
                .collect();
            if marks.is_empty() {
                continue;
            }
            let has_sign = marks
                .iter()
                .any(|mark| matches!(&mark.kind, MarkKind::Glyph(_)));
            let has_hook = marks
                .iter()
                .any(|mark| matches!(&mark.kind, MarkKind::Line(line) if line.from.x == line.to.x));
            systems_drawing_it.push((has_sign, has_hook));
        }
    }
    assert_eq!(
        systems_drawing_it,
        vec![(true, false), (false, false), (false, true)],
        "the opening system should carry the sign with no hook, the middle system \
         (wholly inside the line) neither, and the resuming one a hook with no sign"
    );
}

/// One staff, four quarters climbing from C6, with an octave line over the
/// middle two chords named `from` first or `to` first depending on `reverse`.
fn reversible_octave_line_score(reverse: bool) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [Step::C, Step::D, Step::E, Step::F] {
        voice.events.push(note(step, 6, NoteValue::Quarter));
    }
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    let (from, to) = if reverse {
        ((0, 0, 0, 2), (0, 0, 0, 1))
    } else {
        ((0, 0, 0, 1), (0, 0, 0, 2))
    };
    span(&mut score, SpannerKind::OctaveLine { octaves: 1 }, from, to);
    score
}

/// The source may name a spanner's later end first; the mark drawn should not
/// notice.
#[test]
fn a_reversed_octave_line_draws_like_the_forward_one() {
    let font = font_or_skip!();
    let marks_of = |reverse| {
        let score = reversible_octave_line_score(reverse);
        let layout = engrave(&score, &font, &NominalText, &options());
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.role() == MarkRole::OctaveLine)
            .map(|mark| mark.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        marks_of(false),
        marks_of(true),
        "the spanner's from/to order should not change where the line is drawn"
    );
}

/// A line over a single chord has one id at both ends; it still has to open
/// and close there rather than run on to the end of the system.
#[test]
fn an_octave_line_over_one_chord_opens_and_closes_on_it() {
    let font = font_or_skip!();
    let mut score = reversible_octave_line_score(false);
    score.parts[0].spanners.clear();
    span(
        &mut score,
        SpannerKind::OctaveLine { octaves: 1 },
        (0, 0, 0, 1),
        (0, 0, 0, 1),
    );
    let layout = engrave(&score, &font, &NominalText, &options());
    let marks: Vec<&Mark> = layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.role() == MarkRole::OctaveLine)
        .collect();
    let signs = marks
        .iter()
        .filter(|mark| matches!(&mark.kind, MarkKind::Glyph(_)))
        .count();
    let hooks = marks
        .iter()
        .filter(|mark| matches!(&mark.kind, MarkKind::Line(line) if line.from.x == line.to.x))
        .count();
    assert_eq!(
        (signs, hooks),
        (1, 1),
        "one sign and one hook, at the one chord"
    );
}

/// Two octave lines on one staff, one shallow and one deep, overlapping at
/// the middle two chords: `deep_first` pushes them in each order in turn, so
/// the magnitude rule can be checked independent of spanner order.
fn overlapping_octave_line_score(deep_first: bool) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [Step::C, Step::D, Step::E, Step::F] {
        voice.events.push(note(step, 6, NoteValue::Quarter));
    }
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    let push_shallow = |score: &mut Score| {
        span(
            score,
            SpannerKind::OctaveLine { octaves: 1 },
            (0, 0, 0, 1),
            (0, 0, 0, 2),
        )
    };
    let push_deep = |score: &mut Score| {
        span(
            score,
            SpannerKind::OctaveLine { octaves: 2 },
            (0, 0, 0, 0),
            (0, 0, 0, 3),
        )
    };
    if deep_first {
        push_deep(&mut score);
        push_shallow(&mut score);
    } else {
        push_shallow(&mut score);
        push_deep(&mut score);
    }
    score
}

/// Where two octave lines overlap, the one with the larger magnitude wins,
/// whichever was named first in the score.
#[test]
fn the_larger_magnitude_octave_line_wins_where_two_overlap() {
    let font = font_or_skip!();
    for deep_first in [false, true] {
        let score = overlapping_octave_line_score(deep_first);
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];

        let d6 = chord_at(&score, 0, 0, 0, 1);
        let expected_y = staff.top
            + staffpos::offset(staffpos::note_position(&Clef::TREBLE, &d6.notes[0]) - 7 * 2);
        assert!(
            (notehead_position(staff, d6.notes[0].id).y - expected_y).abs() < 1e-4,
            "the deeper line should win over the shallow one (deep_first={deep_first})"
        );
    }
}

/// A fermata on a note that carries a staccato to clear, one that needs a
/// ledger line cleared, one below the staff with a longer shape, one on a
/// second voice, and one on a chord shifted onto the other staff.
fn fermata_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;

    let mut voice1 = Voice::new(1);
    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
    g4.stem = StemDirection::Up;
    g4.articulations = vec![Articulation::Staccato];
    g4.fermata = Some(Fermata::default());
    voice1.events.push(Event::Chord(g4));

    let mut c6 = Chord::single(Pitch::new(Step::C, 0, 6), Duration::new(NoteValue::Quarter));
    c6.stem = StemDirection::Down;
    c6.fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: Some(Placement::Above),
    });
    voice1.events.push(Event::Chord(c6));

    let mut e5 = Chord::single(Pitch::new(Step::E, 0, 5), Duration::new(NoteValue::Half));
    e5.fermata = Some(Fermata {
        shape: FermataShape::Long,
        placement: Some(Placement::Below),
    });
    voice1.events.push(Event::Chord(e5));
    upper.voices.push(voice1);

    let mut voice2 = Voice::new(2);
    voice2
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    let mut c4 = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
    c4.stem = StemDirection::Down;
    c4.fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: Some(Placement::Below),
    });
    voice2.events.push(Event::Chord(c4));
    upper.voices.push(voice2);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut e4 = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    e4.staff_shift = -1;
    e4.fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: Some(Placement::Above),
    });
    voice.events.push(Event::Chord(e4));
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 3),
        Duration::dotted(NoteValue::Half, 1),
    )));
    lower.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// The mark of `role` sourced by `id`, wherever on `staff` it was drawn.
fn mark_of(staff: &StaffLayout, role: MarkRole, id: Id) -> &Mark {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .find(|mark| mark.role() == role && mark.source.is_some_and(|source| source.id == id))
        .unwrap_or_else(|| panic!("no {role:?} sourced by id {}", id.number()))
}

/// Every mark of `role` sourced by `id`, wherever on `staff` it was drawn.
fn marks_of(staff: &StaffLayout, role: MarkRole, id: Id) -> Vec<&Mark> {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| mark.role() == role && mark.source.is_some_and(|source| source.id == id))
        .collect()
}

/// The canonical glyph name of a `GlyphMark`.
fn glyph_name(mark: &Mark) -> &'static str {
    match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.glyph,
        _ => panic!("expected a glyph mark"),
    }
}

#[test]
fn fermatas_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = fermata_score();
    score.assign_ids();
    check("fermatas", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);

    let g4 = chord_at(&score, 0, 0, 0, 0);
    let c6 = chord_at(&score, 0, 0, 0, 1);
    let e5 = chord_at(&score, 0, 0, 0, 2);
    let c4 = chord_at(&score, 0, 0, 1, 1);
    let e4 = chord_at(&score, 1, 0, 0, 0);

    for chord in [g4, c6, e5, c4, e4] {
        let mark = mark_of(upper, MarkRole::Fermata, chord.id);
        assert_eq!(
            mark.source,
            Some(Source::attached(chord.id, Attached::Fermata, 0))
        );
    }

    // The default placement draws above, on the side its own staccato was
    // pushed to as well (two voices force the upper one's marks outward);
    // the fermata must still clear it.
    let fermata = mark_of(upper, MarkRole::Fermata, g4.id);
    assert_eq!(glyph_name(fermata), "fermataAbove");
    let staccato = mark_of(upper, MarkRole::Articulation, g4.id);
    assert!(
        bounds(fermata, &metrics).bottom < upper.top,
        "the fermata should clear the staff top"
    );
    assert!(
        bounds(fermata, &metrics).bottom < bounds(staccato, &metrics).top,
        "the fermata should clear the staccato above it"
    );

    // C6 sits above the staff on ledger lines the fermata has to clear too.
    let fermata = mark_of(upper, MarkRole::Fermata, c6.id);
    let top_ledger = upper
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| {
            mark.role() == MarkRole::LedgerLine && mark.source == Some(Source::new(c6.id))
        })
        .min_by(|a, b| {
            bounds(a, &metrics)
                .top
                .partial_cmp(&bounds(b, &metrics).top)
                .unwrap()
        })
        .expect("a ledger line was not drawn for C6");
    assert!(
        bounds(fermata, &metrics).bottom < bounds(top_ledger, &metrics).top,
        "the fermata should clear the top ledger line"
    );

    // E5's fermata is inverted and sits below the staff.
    let fermata = mark_of(upper, MarkRole::Fermata, e5.id);
    assert_eq!(glyph_name(fermata), "fermataLongBelow");
    let staff_bottom = upper.top + staffpos::offset(0);
    assert!(
        bounds(fermata, &metrics).top > staff_bottom,
        "the fermata should sit below the staff"
    );

    // The second voice's fermata is drawn too, inverted as its source said.
    let fermata = mark_of(upper, MarkRole::Fermata, c4.id);
    assert_eq!(glyph_name(fermata), "fermataBelow");

    // The shifted chord's fermata moved to the upper staff along with it,
    // and clears that staff rather than the lower one it was written on.
    let fermata = mark_of(upper, MarkRole::Fermata, e4.id);
    assert!(
        bounds(fermata, &metrics).bottom < upper.top,
        "the shifted chord's fermata should clear the upper staff"
    );
    assert!(
        lower.measures[0]
            .marks
            .iter()
            .all(|mark| !(mark.role() == MarkRole::Fermata
                && mark.source.is_some_and(|source| source.id == e4.id))),
        "the shifted chord's fermata should have moved off the lower staff"
    );
}

/// A fermata on a rest inside a bar, one on an invisible spacer that must
/// draw nothing, and one over a whole-bar rest that must keep its bar out of
/// the multi-measure rest gathered around it.
fn fermata_rest_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));

    let mut voice1 = Voice::new(1);
    voice1.events.push(Event::Rest(Rest {
        fermata: Some(Fermata::default()),
        ..Rest::new(Duration::new(NoteValue::Quarter))
    }));
    voice1.events.push(note(Step::C, 4, NoteValue::Quarter));
    voice1.events.push(note(Step::D, 4, NoteValue::Quarter));
    voice1.events.push(note(Step::E, 4, NoteValue::Quarter));
    bar1.voices.push(voice1);

    let mut voice2 = Voice::new(2);
    voice2.events.push(Event::Rest(Rest {
        fermata: Some(Fermata::default()),
        ..Rest::spacer(Duration::new(NoteValue::Whole))
    }));
    bar1.voices.push(voice2);

    let silent = |number: u32| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        measure.voices.push(voice);
        measure
    };

    let mut bar4 = Measure::new(4);
    let mut voice = Voice::new(1);
    voice.events.push(Event::Rest(Rest {
        fermata: Some(Fermata {
            shape: FermataShape::Normal,
            placement: Some(Placement::Above),
        }),
        ..Rest::new(Duration::Measure)
    }));
    bar4.voices.push(voice);
    bar4.right_barline = Barline::Final;

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1, silent(2), silent(3), bar4])],
        ..Score::default()
    }
}

#[test]
fn fermatas_on_rests_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = fermata_rest_score();
    score.assign_ids();
    check("fermata_rests", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // Bars 2-3 gather into one multi-measure rest; bar 4's fermata keeps it
    // out, so it stands on its own beside that gathered rest and bar 1.
    assert_eq!(
        staff.measures.len(),
        3,
        "a bar holding a fermata should not be folded into a multi-measure rest"
    );
    assert_eq!(
        staff.measures[1].number, 2,
        "bars 2-3 should gather together"
    );
    assert_eq!(
        staff.measures[2].number, 4,
        "bar 4 should stand apart, kept out by its fermata"
    );

    let quarter_rest = rest_at(&score, 0, 0, 0, 0);
    let fermata = mark_of(staff, MarkRole::Fermata, quarter_rest.id);
    assert_eq!(
        fermata.source,
        Some(Source::attached(quarter_rest.id, Attached::Fermata, 0))
    );

    let spacer = rest_at(&score, 0, 0, 1, 0);
    assert!(
        staff
            .measures
            .iter()
            .flat_map(|measure| measure.marks.iter())
            .all(|mark| !(mark.role() == MarkRole::Fermata
                && mark.source.is_some_and(|source| source.id == spacer.id))),
        "an invisible rest should draw no fermata"
    );

    let whole_rest = rest_at(&score, 0, 3, 0, 0);
    let fermata = mark_of(staff, MarkRole::Fermata, whole_rest.id);
    let whole_rest_mark = staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .find(|mark| {
            mark.role() == MarkRole::Rest && mark.source == Some(Source::new(whole_rest.id))
        })
        .expect("the whole rest was not drawn");
    let (fermata_glyph, rest_glyph) = match (&fermata.kind, &whole_rest_mark.kind) {
        (MarkKind::Glyph(fermata), MarkKind::Glyph(rest)) => (fermata, rest),
        _ => panic!("expected glyph marks"),
    };
    let fermata_centre = fermata_glyph.position.x + metrics.width(fermata_glyph.glyph) * 0.5;
    let rest_centre = rest_glyph.position.x + metrics.width(rest_glyph.glyph) * 0.5;
    assert!(
        (fermata_centre - rest_centre).abs() < 0.01,
        "the fermata should be centred on the whole rest, got {fermata_centre} vs {rest_centre}"
    );
}

/// A trill above a staccato, a mordent that must clear its own stem, a short
/// trill placed below the staff, a turn stacked under a fermata, and an
/// inverted turn on a beamed eighth that must clear the beam.
fn ornaments_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));

    let mut voice = Voice::new(1);

    let mut d5 = Chord::single(Pitch::new(Step::D, 0, 5), Duration::new(NoteValue::Quarter));
    d5.articulations = vec![Articulation::Staccato];
    d5.ornament = Some(Ornament::new(OrnamentKind::Trill));
    voice.events.push(Event::Chord(d5));

    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
    g4.stem = StemDirection::Up;
    g4.ornament = Some(Ornament::new(OrnamentKind::Mordent));
    voice.events.push(Event::Chord(g4));

    let mut f4 = Chord::single(Pitch::new(Step::F, 0, 4), Duration::new(NoteValue::Quarter));
    f4.ornament = Some(Ornament {
        placement: Some(Placement::Below),
        ..Ornament::new(OrnamentKind::InvertedMordent)
    });
    voice.events.push(Event::Chord(f4));

    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    c5.ornament = Some(Ornament::new(OrnamentKind::Turn));
    c5.fermata = Some(Fermata::default());
    voice.events.push(Event::Chord(c5));

    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    bar2.right_barline = Barline::Final;
    let mut voice = Voice::new(1);

    let mut g4b = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Eighth));
    g4b.stem = StemDirection::Up;
    g4b.beams = vec![BeamAction::Begin];
    g4b.ornament = Some(Ornament::new(OrnamentKind::InvertedTurn));
    voice.events.push(Event::Chord(g4b));

    let mut a4 = Chord::single(Pitch::new(Step::A, 0, 4), Duration::new(NoteValue::Eighth));
    a4.stem = StemDirection::Up;
    a4.beams = vec![BeamAction::End];
    voice.events.push(Event::Chord(a4));

    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));

    bar2.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1, bar2])],
        ..Score::default()
    }
}

#[test]
fn ornaments_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = ornaments_score();
    score.assign_ids();
    check("ornaments", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let d5 = chord_at(&score, 0, 0, 0, 0);
    let g4 = chord_at(&score, 0, 0, 0, 1);
    let f4 = chord_at(&score, 0, 0, 0, 2);
    let c5 = chord_at(&score, 0, 0, 0, 3);
    let g4b = chord_at(&score, 0, 1, 0, 0);

    let expected_glyphs = [
        (d5, "ornamentTrill"),
        (g4, "ornamentMordent"),
        (f4, "ornamentShortTrill"),
        (c5, "ornamentTurn"),
        (g4b, "ornamentTurnInverted"),
    ];
    for (chord, glyph) in expected_glyphs {
        let mark = mark_of(staff, MarkRole::Ornament, chord.id);
        assert_eq!(
            mark.source,
            Some(Source::attached(chord.id, Attached::Ornament, 0))
        );
        assert_eq!(
            glyph_name(mark),
            glyph,
            "wrong glyph for {}",
            chord.id.number()
        );
    }

    // The trill sits outside the staccato, clearing the staff top as well.
    let trill = mark_of(staff, MarkRole::Ornament, d5.id);
    let staccato = mark_of(staff, MarkRole::Articulation, d5.id);
    assert!(
        bounds(trill, &metrics).bottom < staff.top,
        "the trill should clear the staff top"
    );
    assert!(
        bounds(trill, &metrics).bottom < bounds(staccato, &metrics).top,
        "the trill should clear the staccato above it"
    );

    // The mordent stands above its own stem tip.
    let mordent = mark_of(staff, MarkRole::Ornament, g4.id);
    let g4_stem = mark_of(staff, MarkRole::Stem, g4.id);
    let g4_stem_top = match &g4_stem.kind {
        MarkKind::Line(line) => line.from.y.min(line.to.y),
        _ => panic!("expected a line mark"),
    };
    assert!(
        bounds(mordent, &metrics).bottom < g4_stem_top,
        "the mordent should clear its own stem tip"
    );

    // The inverted mordent was placed below and sits clear of the staff.
    let short_trill = mark_of(staff, MarkRole::Ornament, f4.id);
    let staff_bottom = staff.top + staffpos::offset(0);
    assert!(
        bounds(short_trill, &metrics).top > staff_bottom,
        "the short trill should sit below the staff"
    );

    // The fermata stacks outside the turn rather than under it.
    let turn = mark_of(staff, MarkRole::Ornament, c5.id);
    let fermata = mark_of(staff, MarkRole::Fermata, c5.id);
    assert!(
        bounds(fermata, &metrics).bottom < bounds(turn, &metrics).top,
        "the fermata should clear the turn beneath it"
    );

    // The beamed eighth's inverted turn clears the stem tip by at least the
    // beam's own thickness, since the beam is not drawn yet when the chord's
    // ink is measured.
    let inverted_turn = mark_of(staff, MarkRole::Ornament, g4b.id);
    let g4b_stem = mark_of(staff, MarkRole::Stem, g4b.id);
    let g4b_stem_top = match &g4b_stem.kind {
        MarkKind::Line(line) => line.from.y.min(line.to.y),
        _ => panic!("expected a line mark"),
    };
    assert!(
        g4b_stem_top - bounds(inverted_turn, &metrics).bottom >= metrics.beam - 0.01,
        "the inverted turn should clear the stem tip by the beam's thickness"
    );
}

/// A turn with one small accidental below, a turn with one on each side, a
/// trill placed below with its near-side accidental above, and a mordent
/// under a fermata with an accidental above.
fn ornament_accidentals_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    bar1.right_barline = Barline::Final;

    let mut voice = Voice::new(1);

    let mut bb4 = Chord::single(
        Pitch::new(Step::B, -1, 4),
        Duration::new(NoteValue::Quarter),
    );
    bb4.ornament = Some(Ornament {
        accidental_below: Some(Accidental::Natural),
        ..Ornament::new(OrnamentKind::Turn)
    });
    voice.events.push(Event::Chord(bb4));

    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
    g4.ornament = Some(Ornament {
        accidental_below: Some(Accidental::Sharp),
        accidental_above: Some(Accidental::Flat),
        ..Ornament::new(OrnamentKind::Turn)
    });
    voice.events.push(Event::Chord(g4));

    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    c5.stem = StemDirection::Down;
    c5.ornament = Some(Ornament {
        placement: Some(Placement::Below),
        accidental_above: Some(Accidental::Sharp),
        ..Ornament::new(OrnamentKind::Trill)
    });
    voice.events.push(Event::Chord(c5));

    let mut e5 = Chord::single(Pitch::new(Step::E, 0, 5), Duration::new(NoteValue::Quarter));
    e5.ornament = Some(Ornament {
        accidental_above: Some(Accidental::Natural),
        ..Ornament::new(OrnamentKind::Mordent)
    });
    e5.fermata = Some(Fermata::default());
    voice.events.push(Event::Chord(e5));

    bar1.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1])],
        ..Score::default()
    }
}

/// A GlyphMark's scale, panicking on anything else.
fn glyph_scale(mark: &Mark) -> f32 {
    match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.scale,
        _ => panic!("expected a glyph mark"),
    }
}

#[test]
fn ornament_accidentals_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = ornament_accidentals_score();
    score.assign_ids();
    check("ornament_accidentals", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let bb4 = chord_at(&score, 0, 0, 0, 0);
    let g4 = chord_at(&score, 0, 0, 0, 1);
    let c5 = chord_at(&score, 0, 0, 0, 2);
    let e5 = chord_at(&score, 0, 0, 0, 3);

    // Every accidental mark on an ornament is role Ornament, sourced by its
    // chord's id, and scaled down like a grace note; the ornament glyph
    // itself stays full size.
    for chord in [bb4, g4, c5, e5] {
        for mark in marks_of(staff, MarkRole::Ornament, chord.id) {
            assert_eq!(
                mark.source,
                Some(Source::attached(chord.id, Attached::Ornament, 0))
            );
            if glyph_name(mark).starts_with("accidental") {
                assert_eq!(
                    glyph_scale(mark),
                    0.6,
                    "an ornament accidental should be scaled to 0.6"
                );
            } else {
                assert_eq!(
                    glyph_scale(mark),
                    1.0,
                    "the ornament glyph itself should not be scaled"
                );
            }
        }
    }

    // The natural is accidental_below, the near side for an ornament above,
    // so it lands between the turn and the staff.
    let bb4_marks = marks_of(staff, MarkRole::Ornament, bb4.id);
    let bb4_natural = bb4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalNatural")
        .expect("no natural drawn on the Bb4 turn");
    let bb4_turn = bb4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "ornamentTurn")
        .expect("no turn drawn on Bb4");
    assert!(
        bounds(bb4_natural, &metrics).top > bounds(bb4_turn, &metrics).bottom,
        "the natural should sit below the turn"
    );
    assert!(
        bounds(bb4_natural, &metrics).bottom < staff.top,
        "the natural should clear the staff top"
    );

    // The flat, turn and sharp stack top to bottom with no overlap.
    let g4_marks = marks_of(staff, MarkRole::Ornament, g4.id);
    let g4_flat = g4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalFlat")
        .expect("no flat drawn on the G4 turn");
    let g4_turn = g4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "ornamentTurn")
        .expect("no turn drawn on G4");
    let g4_sharp = g4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalSharp")
        .expect("no sharp drawn on the G4 turn");
    assert!(
        bounds(g4_flat, &metrics).bottom < bounds(g4_turn, &metrics).top,
        "the flat should clear the turn beneath it"
    );
    assert!(
        bounds(g4_turn, &metrics).bottom < bounds(g4_sharp, &metrics).top,
        "the turn should clear the sharp beneath it"
    );

    // The trill was placed below; its near-side accidental (above it) sits
    // between the staff bottom and the trill.
    let c5_marks = marks_of(staff, MarkRole::Ornament, c5.id);
    let c5_sharp = c5_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalSharp")
        .expect("no sharp drawn on the C5 trill");
    let c5_trill = c5_marks
        .iter()
        .find(|mark| glyph_name(mark) == "ornamentTrill")
        .expect("no trill drawn on C5");
    let staff_bottom = staff.top + staffpos::offset(0);
    assert!(
        bounds(c5_sharp, &metrics).top > staff_bottom,
        "the sharp should sit below the staff"
    );
    assert!(
        bounds(c5_sharp, &metrics).bottom < bounds(c5_trill, &metrics).top,
        "the sharp should clear the trill beneath it"
    );

    // The fermata stacks outside the whole mordent/accidental stack.
    let e5_marks = marks_of(staff, MarkRole::Ornament, e5.id);
    let e5_natural = e5_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalNatural")
        .expect("no natural drawn on the E5 mordent");
    let e5_fermata = mark_of(staff, MarkRole::Fermata, e5.id);
    assert!(
        bounds(e5_fermata, &metrics).bottom < bounds(e5_natural, &metrics).top,
        "the fermata should clear the natural above the mordent"
    );
}

/// One treble staff, one 4/4 bar: a quarter G4 with a delayed turn, a dotted
/// quarter A4 with a delayed inverted turn and a sharp below it, an eighth
/// B4 with a slashed turn, and a quarter C5 — the bar's last event — with a
/// delayed turn and a fermata.
fn delayed_turns_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    bar1.right_barline = Barline::Final;

    let mut voice = Voice::new(1);

    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
    g4.ornament = Some(Ornament::new(OrnamentKind::DelayedTurn));
    voice.events.push(Event::Chord(g4));

    let mut a4 = Chord::single(
        Pitch::new(Step::A, 0, 4),
        Duration::dotted(NoteValue::Quarter, 1),
    );
    a4.ornament = Some(Ornament {
        accidental_below: Some(Accidental::Sharp),
        ..Ornament::new(OrnamentKind::DelayedInvertedTurn)
    });
    voice.events.push(Event::Chord(a4));

    let mut b4 = Chord::single(Pitch::new(Step::B, 0, 4), Duration::new(NoteValue::Eighth));
    b4.ornament = Some(Ornament::new(OrnamentKind::SlashedTurn));
    voice.events.push(Event::Chord(b4));

    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    c5.ornament = Some(Ornament::new(OrnamentKind::DelayedTurn));
    c5.fermata = Some(Fermata::default());
    voice.events.push(Event::Chord(c5));

    bar1.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1])],
        ..Score::default()
    }
}

#[test]
fn delayed_turns_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = delayed_turns_score();
    score.assign_ids();
    check("delayed_turns", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let g4 = chord_at(&score, 0, 0, 0, 0);
    let a4 = chord_at(&score, 0, 0, 0, 1);
    let b4 = chord_at(&score, 0, 0, 0, 2);
    let c5 = chord_at(&score, 0, 0, 0, 3);

    let head_width = metrics.width("noteheadBlack");

    // Every delayed/slashed turn mark is role Ornament, sourced by its chord.
    for chord in [g4, b4, c5] {
        let mark = mark_of(staff, MarkRole::Ornament, chord.id);
        assert_eq!(
            mark.source,
            Some(Source::attached(chord.id, Attached::Ornament, 0))
        );
    }
    for mark in marks_of(staff, MarkRole::Ornament, a4.id) {
        assert_eq!(
            mark.source,
            Some(Source::attached(a4.id, Attached::Ornament, 0))
        );
    }

    // The G4's turn sits between the chord and the A4, centred on the gap.
    let g4_turn = mark_of(staff, MarkRole::Ornament, g4.id);
    assert_eq!(glyph_name(g4_turn), "ornamentTurn");
    let g4_turn_bounds = bounds(g4_turn, &metrics);
    let g4_turn_centre = (g4_turn_bounds.left + g4_turn_bounds.right) * 0.5;
    let g4_right = notehead_position(staff, g4.notes[0].id).x + head_width;
    let a4_left = notehead_position(staff, a4.notes[0].id).x;
    assert!(
        g4_turn_centre > g4_right && g4_turn_centre < a4_left,
        "the delayed turn should sit between the chord and the next onset"
    );
    assert!(
        (g4_turn_centre - (g4_right + a4_left) * 0.5).abs() < 0.01,
        "the delayed turn should centre on the gap it fills"
    );

    // The A4's turn clears its own augmentation dot, and its sharp stacks
    // below it (the near side for an ornament placed above).
    let a4_marks = marks_of(staff, MarkRole::Ornament, a4.id);
    let a4_turn = *a4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "ornamentTurnInverted")
        .expect("no inverted turn drawn on A4");
    let a4_sharp = *a4_marks
        .iter()
        .find(|mark| glyph_name(mark) == "accidentalSharp")
        .expect("no sharp drawn on A4");
    let a4_dot = mark_of(staff, MarkRole::AugmentationDot, a4.notes[0].id);
    assert!(
        bounds(a4_turn, &metrics).left >= bounds(a4_dot, &metrics).right - 0.01,
        "the delayed inverted turn should clear its own augmentation dot"
    );
    assert!(
        bounds(a4_sharp, &metrics).top > bounds(a4_turn, &metrics).bottom,
        "the sharp should stack below the turn"
    );
    let a4_turn_centre = (bounds(a4_turn, &metrics).left + bounds(a4_turn, &metrics).right) * 0.5;
    let a4_dot_right = bounds(a4_dot, &metrics).right;
    let b4_left = notehead_position(staff, b4.notes[0].id).x;
    assert!(
        (a4_turn_centre - (a4_dot_right + b4_left) * 0.5).abs() < 0.01,
        "the delayed inverted turn should centre on the gap after the dot"
    );

    // The slashed turn draws Bravura's dedicated glyph, centred on the head
    // like any other (non-delayed) ornament.
    let b4_turn = mark_of(staff, MarkRole::Ornament, b4.id);
    assert_eq!(glyph_name(b4_turn), "ornamentTurnSlash");
    let b4_turn_bounds = bounds(b4_turn, &metrics);
    let b4_turn_centre = (b4_turn_bounds.left + b4_turn_bounds.right) * 0.5;
    let b4_head_centre = notehead_position(staff, b4.notes[0].id).x + head_width * 0.5;
    assert!(
        (b4_turn_centre - b4_head_centre).abs() < 0.01,
        "the slashed turn should centre on the head"
    );

    // The C5 is the bar's last event, so its turn runs up to the barline
    // rather than to a next onset.
    let c5_turn = mark_of(staff, MarkRole::Ornament, c5.id);
    let c5_turn_bounds = bounds(c5_turn, &metrics);
    let c5_turn_centre = (c5_turn_bounds.left + c5_turn_bounds.right) * 0.5;
    let c5_right = notehead_position(staff, c5.notes[0].id).x + head_width;
    let bar1_measure_id = staff_of(&score, 0, 0).measures[0].id;
    let barline_left = marks_of(staff, MarkRole::Barline, bar1_measure_id)
        .iter()
        .map(|mark| bounds(mark, &metrics).left)
        .fold(f32::MAX, f32::min);
    assert!(
        barline_left < f32::MAX,
        "the bar's own barline should be drawn"
    );
    assert!(
        c5_turn_centre > c5_right && c5_turn_centre < barline_left,
        "the delayed turn should sit between the C5 and the barline"
    );

    // Its fermata sits exactly where a fermata alone would: the delayed turn
    // does not push it outward, since it sits beside the chord, not over it.
    let c5_fermata_y =
        |staff: &StaffLayout, id: Id| match &mark_of(staff, MarkRole::Fermata, id).kind {
            MarkKind::Glyph(glyph) => glyph.position.y,
            _ => panic!("expected a glyph mark"),
        };
    let with_turn_y = c5_fermata_y(staff, c5.id);

    let mut without_turn = delayed_turns_score();
    let mut plain_c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    plain_c5.fermata = Some(Fermata::default());
    without_turn.parts[0].staves[0].measures[0].voices[0].events[3] = Event::Chord(plain_c5);
    without_turn.assign_ids();
    let without_layout = engrave(&without_turn, &font, &NominalText, &options());
    let without_staff = &without_layout.pages[0].systems[0].staves[0];
    let without_c5 = chord_at(&without_turn, 0, 0, 0, 3);
    let without_turn_y = c5_fermata_y(without_staff, without_c5.id);
    assert!(
        (with_turn_y - without_turn_y).abs() < 1e-4,
        "a delayed turn on the same chord should not move its fermata"
    );
}

/// One treble staff, three bars: a half `tr` G4 whose trill line starts and
/// stops on itself, followed by a half A4; a quarter C5 with no `tr` whose
/// line stops on the following quarter D5, followed by a half rest; and a
/// whole F5 filling its own bar, with a below-side line starting and
/// stopping on itself, right before a `Final` barline.
fn trill_lines_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Half));
    g4.ornament = Some(Ornament::new(OrnamentKind::Trill));
    voice.events.push(Event::Chord(g4));
    voice.events.push(note(Step::A, 4, NoteValue::Half));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    bar3.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::F, 5, NoteValue::Whole));
    bar3.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1, bar2, bar3])],
        ..Score::default()
    };
    span(
        &mut score,
        SpannerKind::TrillLine,
        (0, 0, 0, 0),
        (0, 0, 0, 0),
    );
    span(
        &mut score,
        SpannerKind::TrillLine,
        (0, 1, 0, 0),
        (0, 1, 0, 1),
    );
    // Built by hand, rather than through `span`, to give it a side: the
    // helper always leaves `placement` to the engraver.
    score.assign_ids();
    let f5 = chord_at(&score, 0, 2, 0, 0).id;
    score.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::TrillLine, f5, f5).with_placement(Some(Placement::Below)));
    score.assign_ids();
    score
}

/// Every mark of a trill line, wherever in the layout it landed.
fn trill_marks(layout: &Layout, spanner: Id) -> Vec<&Mark> {
    layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.source == Some(Source::new(spanner)))
        .collect()
}

#[test]
fn trill_lines_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = trill_lines_score();
    score.assign_ids();
    check("trill_lines", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let g4 = chord_at(&score, 0, 0, 0, 0);
    let a4 = chord_at(&score, 0, 0, 0, 1);
    let c5 = chord_at(&score, 0, 1, 0, 0);
    let d5_rest = rest_at(&score, 0, 1, 0, 2);
    let f5 = chord_at(&score, 0, 2, 0, 0);

    let bar1_spanner = score.parts[0].spanners[0].id;
    let bar2_spanner = score.parts[0].spanners[1].id;
    let bar3_spanner = score.parts[0].spanners[2].id;

    // Every mark of a trill line is a wiggle, sourced by its spanner: a click
    // anywhere on it should select the line.
    let wiggle_x = |mark: &Mark| match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.position.x,
        _ => panic!("expected a glyph mark"),
    };
    for spanner in [bar1_spanner, bar2_spanner, bar3_spanner] {
        let marks = trill_marks(&layout, spanner);
        assert!(
            !marks.is_empty(),
            "the line should draw at least one wiggle"
        );
        for mark in &marks {
            assert_eq!(mark.role(), MarkRole::TrillLine);
            assert_eq!(glyph_name(mark), "wiggleTrill");
        }
    }

    // Bar 1's wiggles start right of the `tr` and sit at its own height.
    let tr = mark_of(staff, MarkRole::Ornament, g4.id);
    let tr_bounds = bounds(tr, &metrics);
    let tr_middle = (tr_bounds.top + tr_bounds.bottom) * 0.5;

    let mut bar1_wiggles = trill_marks(&layout, bar1_spanner);
    bar1_wiggles.sort_by(|a, b| wiggle_x(a).partial_cmp(&wiggle_x(b)).unwrap());
    let first = *bar1_wiggles.first().unwrap();
    assert!(
        bounds(first, &metrics).left > tr_bounds.right,
        "the first wiggle should start right of the tr"
    );
    let first_bounds = bounds(first, &metrics);
    let first_middle = (first_bounds.top + first_bounds.bottom) * 0.5;
    assert!(
        (first_middle - tr_middle).abs() < 0.01,
        "the wiggle should sit at the tr's own height"
    );

    // The last wiggle stops short of the A4 that follows the line.
    let last = *bar1_wiggles.last().unwrap();
    let a4_left = notehead_position(staff, a4.notes[0].id).x;
    assert!(
        bounds(last, &metrics).right < a4_left,
        "the last wiggle should stop before the note that follows the line"
    );

    // Bar 2's line has no `tr`: it starts at the C5, sits above the staff,
    // and stops before the half rest that follows the D5 it runs to (D5 is
    // not the measure's last event, so this exercises `next_onset` rather
    // than the barline case bar 3 covers below).
    let mut bar2_wiggles = trill_marks(&layout, bar2_spanner);
    bar2_wiggles.sort_by(|a, b| wiggle_x(a).partial_cmp(&wiggle_x(b)).unwrap());
    let bar2_first = *bar2_wiggles.first().unwrap();
    let c5_left = notehead_position(staff, c5.notes[0].id).x;
    assert!(
        bounds(bar2_first, &metrics).left >= c5_left - 0.01,
        "the line should start at or after the C5"
    );
    assert!(
        bounds(bar2_first, &metrics).bottom < staff.top,
        "the line should sit above the staff"
    );
    let rest_x = match &mark_of(staff, MarkRole::Rest, d5_rest.id).kind {
        MarkKind::Glyph(glyph) => glyph.position.x,
        _ => panic!("expected a glyph mark"),
    };
    let bar2_last = *bar2_wiggles.last().unwrap();
    assert!(
        bounds(bar2_last, &metrics).right < rest_x,
        "the line should stop before the rest that follows the D5 it runs to"
    );

    // Bar 3's F5 fills the whole measure, so its line — with no next onset
    // of its own to stop short of — runs up to the `Final` barline's own
    // ink instead, clear of both the thin and the thick strokes. Placed
    // below, it also sits clear of the staff bottom.
    let mut bar3_wiggles = trill_marks(&layout, bar3_spanner);
    bar3_wiggles.sort_by(|a, b| wiggle_x(a).partial_cmp(&wiggle_x(b)).unwrap());
    let bar3_first = *bar3_wiggles.first().unwrap();
    let f5_left = notehead_position(staff, f5.notes[0].id).x;
    assert!(
        bounds(bar3_first, &metrics).left >= f5_left - 0.01,
        "the line should start at or after the F5"
    );
    let staff_bottom = staff.top + staffpos::offset(0);
    assert!(
        bounds(bar3_first, &metrics).top > staff_bottom,
        "the line should sit below the staff"
    );
    let bar3_measure_id = staff_of(&score, 0, 0).measures[2].id;
    let barline_left = marks_of(staff, MarkRole::Barline, bar3_measure_id)
        .iter()
        .map(|mark| bounds(mark, &metrics).left)
        .fold(f32::MAX, f32::min);
    assert!(
        barline_left < f32::MAX,
        "bar 3's own barline should be drawn"
    );
    let bar3_last = *bar3_wiggles.last().unwrap();
    assert!(
        bounds(bar3_last, &metrics).right < barline_left,
        "the line should stop clear of the Final barline's own ink, not merely before its x"
    );
}

/// A trill line running from bar 1 to bar 3: a `tr` G4 filling bar 1, a bare
/// B4 filling bar 2 (under the line but naming neither of its ends), and bar
/// 3 holding a quarter rest, quarter C5 (the stop), quarter D5 and a closing
/// quarter rest — the leading rest clears space between the system's own
/// left edge and the C5 the line actually stops on, so a stub starting from
/// music left reads as distinct from one anchored on the C5 itself.
fn trill_line_across_systems_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Whole));
    g4.ornament = Some(Ornament::new(OrnamentKind::Trill));
    voice.events.push(Event::Chord(g4));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Whole));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    bar3.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    voice.events.push(note(Step::D, 5, NoteValue::Quarter));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    bar3.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1, bar2, bar3])],
        ..Score::default()
    };
    span(
        &mut score,
        SpannerKind::TrillLine,
        (0, 0, 0, 0),
        (0, 2, 0, 1),
    );
    score
}

/// A page left with only a couple of staff spaces of usable width, so that
/// even the plainest bar's own natural width exceeds it: `break_systems`
/// always keeps at least one measure per system regardless of width, so this
/// forces exactly one measure per system. Nothing drawn is actually
/// shrunk to fit: a measure keeps its natural width because `solve_stretch`
/// returns a stretch of 1.0 whenever that width already exceeds the page's.
fn one_measure_per_system_options() -> EngraveOptions {
    let mut opts = options();
    opts.page.margins.left = 104.0;
    opts.page.margins.right = 104.0;
    opts
}

/// Mirrors `WIGGLE_ADVANCE` in `plan.rs`, which is private there: the most a
/// run of wiggles stops short of an edge it has no note to clear.
const WIGGLE_ADVANCE: f32 = 0.948;

/// A trill line spanning three systems, one bar apiece: the opening one has
/// a start and no stop, the middle one holds neither end and is owed a
/// pass-through segment, and the closing one has a stop and no start.
#[test]
fn trill_line_crosses_systems() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = trill_line_across_systems_score();
    let layout = engrave(
        &score,
        &font,
        &NominalText,
        &one_measure_per_system_options(),
    );

    let spanner = score.parts[0].spanners[0].id;
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert_eq!(
        systems.len(),
        3,
        "one bar per system should give exactly one system per bar"
    );

    fn wiggles_of<'a>(system: &'a SystemLayout, metrics: &Metrics, spanner: Id) -> Vec<&'a Mark> {
        let mut marks: Vec<&Mark> = system
            .marks()
            .filter(|mark| {
                mark.source == Some(Source::new(spanner)) && mark.role() == MarkRole::TrillLine
            })
            .collect();
        marks.sort_by(|a, b| {
            bounds(a, metrics)
                .left
                .partial_cmp(&bounds(b, metrics).left)
                .unwrap()
        });
        marks
    }
    for &system in &systems {
        assert!(
            !wiggles_of(system, &metrics, spanner).is_empty(),
            "every system this line crosses should draw at least one wiggle"
        );
    }

    let d5 = chord_at(&score, 0, 2, 0, 2);

    // System 1 opens the line: no stop of its own here, so it runs to the
    // system's own right edge, stopping short by less than one wiggle.
    let first_system_wiggles = wiggles_of(systems[0], &metrics, spanner);
    let first_last = *first_system_wiggles.last().unwrap();
    assert!(
        systems[0].right - bounds(first_last, &metrics).right < WIGGLE_ADVANCE,
        "system 1's wiggles should reach within one wiggle of the system's right edge"
    );

    // System 2 holds neither end: the pass-through segment runs the full
    // music width, from its own left edge (just past its own clef, the
    // usual music-left mark) to within one wiggle of its right.
    let second_system_wiggles = wiggles_of(systems[1], &metrics, spanner);
    let second_first = *second_system_wiggles.first().unwrap();
    let second_last = *second_system_wiggles.last().unwrap();
    let second_clef_right = clef_marks(&systems[1].staves[0])
        .first()
        .map(|clef| bounds(clef, &metrics).right)
        .expect("system 2 should open with a clef");
    assert!(
        bounds(second_first, &metrics).left >= second_clef_right
            && bounds(second_first, &metrics).left < second_clef_right + 2.0,
        "system 2's line should start right after its own clef, with no note of its own to anchor on"
    );
    assert!(
        systems[1].right - bounds(second_last, &metrics).right < WIGGLE_ADVANCE,
        "system 2's wiggles should reach within one wiggle of the system's right edge"
    );
    for pair in second_system_wiggles.windows(2) {
        let gap = bounds(pair[1], &metrics).left - bounds(pair[0], &metrics).left;
        assert!(
            (gap - WIGGLE_ADVANCE).abs() < 0.01,
            "system 2's wiggles should be one evenly spaced run, proving the pass-through \
             segment was drawn exactly once rather than as overlapping or duplicated pieces"
        );
    }

    // System 3 closes the line: no start of its own here, so it opens right
    // after its own clef, well before the C5 it actually stops on, and ends
    // before the D5 that follows the stop chord.
    let third_system_wiggles = wiggles_of(systems[2], &metrics, spanner);
    let third_first = *third_system_wiggles.first().unwrap();
    let third_last = *third_system_wiggles.last().unwrap();
    let staff = &systems[2].staves[0];
    let third_clef_right = clef_marks(staff)
        .first()
        .map(|clef| bounds(clef, &metrics).right)
        .expect("system 3 should open with a clef");
    let d5_left = notehead_position(staff, d5.notes[0].id).x;
    assert!(
        bounds(third_first, &metrics).left >= third_clef_right
            && bounds(third_first, &metrics).left < third_clef_right + 2.0,
        "system 3's line should start right after its own clef, well before the C5 it stops on"
    );
    assert!(
        bounds(third_last, &metrics).right < d5_left,
        "system 3's line should stop before the D5 that follows the stop chord"
    );
}

/// Mirrors `ORNAMENT_GAP` in `plan.rs`, which is private there.
const ORNAMENT_GAP: f32 = 0.5;

/// Asserts that each of `wiggles` stands [`ORNAMENT_GAP`] beyond whatever of
/// the notes on `staff` it runs over, on the side the line is on.
fn assert_clears_notes(staff: &StaffLayout, metrics: &Metrics, wiggles: &[&Mark], above: bool) {
    let notes: Vec<Rect> = staff
        .measures
        .iter()
        .flat_map(|measure| &measure.marks)
        .filter(|mark| {
            matches!(
                mark.role(),
                MarkRole::Notehead | MarkRole::Stem | MarkRole::LedgerLine | MarkRole::Accidental
            )
        })
        .map(|mark| bounds(mark, metrics))
        .collect();
    for wiggle in wiggles {
        let wiggle = bounds(wiggle, metrics);
        for note in &notes {
            if wiggle.right <= note.left || wiggle.left >= note.right {
                continue;
            }
            let clearance = if above {
                note.top - wiggle.bottom
            } else {
                wiggle.top - note.bottom
            };
            assert!(
                clearance > ORNAMENT_GAP - 0.01,
                "the line should clear the notes under it: {wiggle:?} against {note:?}"
            );
        }
    }
}

fn glyph_y(mark: &Mark) -> f32 {
    match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.position.y,
        _ => panic!("expected a glyph mark"),
    }
}

fn vertical_middle(rect: Rect) -> f32 {
    (rect.top + rect.bottom) * 0.5
}

/// The ornament mark of `chord` drawn with `glyph`.
fn ornament_glyph<'a>(staff: &'a StaffLayout, chord: Id, glyph: &str) -> &'a Mark {
    marks_of(staff, MarkRole::Ornament, chord)
        .into_iter()
        .find(|mark| glyph_name(mark) == glyph)
        .unwrap_or_else(|| panic!("no {glyph} on the chord"))
}

/// One 4/4 bar of quarters opening on `first`, with a trill line from it to
/// the last when `lined`.
fn trill_over_quarters_score(first: Chord, rest: [(Step, i8); 3], lined: bool) -> Score {
    let mut bar = Measure::new(1);
    bar.attributes.clef = Some(Clef::TREBLE);
    bar.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(first));
    for (step, octave) in rest {
        voice.events.push(note(step, octave, NoteValue::Quarter));
    }
    bar.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar])],
        ..Score::default()
    };
    if lined {
        span(
            &mut score,
            SpannerKind::TrillLine,
            (0, 0, 0, 0),
            (0, 0, 0, 3),
        );
    }
    score.assign_ids();
    score
}

fn trilled(step: Step, octave: i8) -> Chord {
    let mut chord = Chord::single(
        Pitch::new(step, 0, octave),
        Duration::new(NoteValue::Quarter),
    );
    chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
    chord
}

#[test]
fn a_trill_line_rises_over_notes_that_reach_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // Written an octave up under an 8va, so that the line also has something
    // standing above it that must make room.
    let score_of = |lined: bool| {
        let mut first = trilled(Step::C, 6);
        first.ornament = Some(Ornament {
            accidental_above: Some(Accidental::Sharp),
            ..Ornament::new(OrnamentKind::Trill)
        });
        first.fermata = Some(Fermata::default());
        let mut score =
            trill_over_quarters_score(first, [(Step::E, 6), (Step::G, 6), (Step::C, 7)], lined);
        span(
            &mut score,
            SpannerKind::OctaveLine { octaves: 1 },
            (0, 0, 0, 0),
            (0, 0, 0, 3),
        );
        score.assign_ids();
        score
    };
    let score = score_of(true);
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let chord = chord_at(&score, 0, 0, 0, 0).id;
    let wiggles = trill_marks(&layout, score.parts[0].spanners[0].id);
    assert!(!wiggles.is_empty());
    assert_clears_notes(staff, &metrics, &wiggles, true);

    let tr = ornament_glyph(staff, chord, "ornamentTrill");
    for wiggle in &wiggles {
        assert!(
            (vertical_middle(bounds(wiggle, &metrics)) - vertical_middle(bounds(tr, &metrics)))
                .abs()
                < 0.01,
            "the tr and the whole line should stand at one height"
        );
    }

    // What was stacked on the `tr` keeps its distance from it.
    let alone = score_of(false);
    let alone_layout = engrave(&alone, &font, &NominalText, &options());
    let alone_staff = &alone_layout.pages[0].systems[0].staves[0];
    let alone_chord = chord_at(&alone, 0, 0, 0, 0).id;
    let alone_tr = ornament_glyph(alone_staff, alone_chord, "ornamentTrill");
    assert!(
        glyph_y(tr) - staff.top < glyph_y(alone_tr) - alone_staff.top - 1.0,
        "the tr should rise"
    );
    let sharp = ornament_glyph(staff, chord, "accidentalSharp");
    let alone_sharp = ornament_glyph(alone_staff, alone_chord, "accidentalSharp");
    let fermata = mark_of(staff, MarkRole::Fermata, chord);
    let alone_fermata = mark_of(alone_staff, MarkRole::Fermata, alone_chord);
    for (mark, alone_mark) in [(sharp, alone_sharp), (fermata, alone_fermata)] {
        assert!(
            ((glyph_y(mark) - glyph_y(tr)) - (glyph_y(alone_mark) - glyph_y(alone_tr))).abs()
                < 0.01,
            "a sign over the tr should rise with it"
        );
    }

    let top = wiggles
        .iter()
        .copied()
        .chain([tr, sharp, fermata])
        .map(|mark| bounds(mark, &metrics).top)
        .fold(f32::MAX, f32::min);
    let octave_bottom = layout.pages[0].systems[0]
        .marks()
        .filter(|mark| mark.role() == MarkRole::OctaveLine)
        .map(|mark| bounds(mark, &metrics).bottom)
        .fold(f32::MIN, f32::max);
    assert!(
        octave_bottom < top,
        "the octave line should stand above the raised trill: {octave_bottom} against {top}"
    );
}

#[test]
fn a_trill_line_clear_of_its_notes_does_not_move() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // F5, the highest, still leaves the line more than an ornament's gap.
    let rest = [(Step::E, 5), (Step::F, 5), (Step::D, 5)];
    let lined = trill_over_quarters_score(trilled(Step::D, 5), rest, true);
    let alone = trill_over_quarters_score(trilled(Step::D, 5), rest, false);
    let tr_of = |score: &Score| {
        let layout = engrave(score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let tr = ornament_glyph(staff, chord_at(score, 0, 0, 0, 0).id, "ornamentTrill");
        (glyph_y(tr), vertical_middle(bounds(tr, &metrics)))
    };
    let (lined_y, tr_middle) = tr_of(&lined);
    assert_eq!(lined_y, tr_of(&alone).0, "the line should not move the tr");

    let layout = engrave(&lined, &font, &NominalText, &options());
    let wiggles = trill_marks(&layout, lined.parts[0].spanners[0].id);
    assert!(!wiggles.is_empty());
    for wiggle in wiggles {
        assert!((vertical_middle(bounds(wiggle, &metrics)) - tr_middle).abs() < 0.01);
    }
}

/// A line with no `tr` is set by the stem tip itself, so scanning the notes
/// under it must read the same stem and not move it.
#[test]
fn a_trill_line_without_a_tr_stays_an_ornament_gap_off_its_longest_stem() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for (above, first, rest) in [
        (true, Step::A, [(Step::G, 4), (Step::G, 4), (Step::G, 4)]),
        (false, Step::D, [(Step::E, 5), (Step::E, 5), (Step::E, 5)]),
    ] {
        let octave = if above { 4 } else { 5 };
        let first = Chord::single(
            Pitch::new(first, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        let mut score = trill_over_quarters_score(first, rest, false);
        let from = chord_at(&score, 0, 0, 0, 0).id;
        let to = chord_at(&score, 0, 0, 0, 3).id;
        let placement = (!above).then_some(Placement::Below);
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::TrillLine, from, to).with_placement(placement));
        score.assign_ids();

        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let MarkKind::Line(stem) = &mark_of(staff, MarkRole::Stem, from).kind else {
            panic!("a stem is a line");
        };
        let wiggle = bounds(
            trill_marks(&layout, score.parts[0].spanners[0].id)[0],
            &metrics,
        );
        let gap = if above {
            stem.from.y.min(stem.to.y) - wiggle.bottom
        } else {
            wiggle.top - stem.from.y.max(stem.to.y)
        };
        assert!(
            (gap - ORNAMENT_GAP).abs() < 0.01,
            "above={above}: the line stands {gap} off the stem tip"
        );
    }
}

#[test]
fn a_trill_line_below_drops_under_notes_that_reach_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut first = trilled(Step::G, 4);
    first.ornament = Some(Ornament {
        placement: Some(Placement::Below),
        ..Ornament::new(OrnamentKind::Trill)
    });
    let score = trill_over_quarters_score(first, [(Step::C, 4), (Step::A, 3), (Step::F, 3)], true);
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let wiggles = trill_marks(&layout, score.parts[0].spanners[0].id);
    assert!(!wiggles.is_empty());
    assert_clears_notes(staff, &metrics, &wiggles, false);
    let tr = ornament_glyph(staff, chord_at(&score, 0, 0, 0, 0).id, "ornamentTrill");
    for wiggle in wiggles {
        assert!(
            (vertical_middle(bounds(wiggle, &metrics)) - vertical_middle(bounds(tr, &metrics)))
                .abs()
                < 0.01
        );
    }
}

/// Each system's line is set by the notes on that system alone.
#[test]
fn a_trill_line_across_systems_rises_only_where_notes_reach_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let low = trill_line_across_systems_score();
    let mut high = trill_line_across_systems_score();
    high.parts[0].staves[0].measures[1].voices[0].events = vec![
        note(Step::A, 5, NoteValue::Half),
        note(Step::C, 6, NoteValue::Half),
    ];
    high.assign_ids();

    // Height of every wiggle against its staff, per system.
    let heights = |score: &Score| -> Vec<Vec<f32>> {
        let layout = engrave(
            score,
            &font,
            &NominalText,
            &one_measure_per_system_options(),
        );
        layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .map(|system| {
                system
                    .marks()
                    .filter(|mark| mark.role() == MarkRole::TrillLine)
                    .map(|mark| glyph_y(mark) - system.staves[0].top)
                    .collect()
            })
            .collect()
    };
    let (low_heights, high_heights) = (heights(&low), heights(&high));
    assert_eq!(high_heights.len(), 3, "one bar per system");
    for system in [0, 2] {
        assert!((high_heights[system][0] - low_heights[system][0]).abs() < 0.01);
    }
    assert!(high_heights[1][0] < low_heights[1][0] - 1.0);

    let layout = engrave(
        &high,
        &font,
        &NominalText,
        &one_measure_per_system_options(),
    );
    let system = &layout.pages[0].systems[1];
    let wiggles: Vec<&Mark> = system
        .marks()
        .filter(|mark| mark.role() == MarkRole::TrillLine)
        .collect();
    assert_clears_notes(&system.staves[0], &metrics, &wiggles, true);
}

/// Mirror `DASHES_LENGTH` and `DASHES_SPACE` in `plan.rs`, which are private
/// there.
const DASHES_PERIOD: f32 = 0.75 + 2.25;

/// A line of dashes opened under words in bar 1 and closed, with no placement
/// of its own, on the third quarter of bar 3, one system per bar: the middle
/// system holds neither end.
#[test]
fn a_dashes_line_continues_across_systems() {
    let font = font_or_skip!();
    let direction = |kind: DirectionKind, placement: Option<Placement>| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut first = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Whole));
    first.directions = vec![
        direction(
            DirectionKind::Words {
                text: "dim.".into(),
                italic: true,
                bold: false,
                size: None,
            },
            Some(Placement::Below),
        ),
        direction(
            DirectionKind::DashesStart { number: 1 },
            Some(Placement::Below),
        ),
    ];
    voice.events.push(Event::Chord(first));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Whole));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    bar3.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    let mut stop = Chord::single(Pitch::new(Step::D, 0, 5), Duration::new(NoteValue::Quarter));
    stop.directions = vec![direction(DirectionKind::DashesStop { number: 1 }, None)];
    voice.events.push(Event::Chord(stop));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    bar3.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![bar1, bar2, bar3])],
        ..Score::default()
    };
    score.assign_ids();

    let layout = engrave(
        &score,
        &font,
        &NominalText,
        &one_measure_per_system_options(),
    );
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert_eq!(systems.len(), 3, "one bar per system");

    let start = Source::attached(chord_at(&score, 0, 0, 0, 0).id, Attached::Direction, 1);
    let stop_head = notehead_position(
        &systems[2].staves[0],
        chord_at(&score, 0, 2, 0, 2).notes[0].id,
    );
    let dashes_of = |system: &SystemLayout| -> Vec<(f32, f32)> {
        let mut dashes: Vec<(f32, f32)> = system
            .marks()
            .filter(|mark| mark.role() == MarkRole::Direction)
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) => {
                    assert_eq!(mark.source, Some(start), "every dash names the start");
                    assert!(
                        line.from.y > system.staves[0].top + 4.0,
                        "every dash is below its staff"
                    );
                    Some((line.from.x, line.to.x))
                }
                _ => None,
            })
            .collect();
        dashes.sort_by(|a, b| a.0.total_cmp(&b.0));
        dashes
    };
    let clef_right = |system: &SystemLayout| {
        clef_marks(&system.staves[0])
            .first()
            .map(|clef| bounds(clef, &Metrics::new(&font, &NominalText)).right)
            .expect("a system opens with a clef")
    };

    let first = dashes_of(systems[0]);
    assert!(
        !first.is_empty(),
        "system 1 draws the dashes after its words"
    );
    let last = first.last().unwrap().1;
    assert!(
        last <= systems[0].right + 1e-3 && last > systems[0].right - DASHES_PERIOD,
        "system 1's dashes should reach its right edge, last={last} right={}",
        systems[0].right
    );

    let second = dashes_of(systems[1]);
    assert!(!second.is_empty(), "system 2 carries the line");
    let opens = second[0].0;
    assert!(
        opens >= clef_right(systems[1]) && opens < clef_right(systems[1]) + 2.0,
        "system 2's dashes should start at its music, past the clef, from={opens}"
    );
    let last = second.last().unwrap().1;
    assert!(
        last <= systems[1].right + 1e-3 && last > systems[1].right - DASHES_PERIOD,
        "system 2's dashes should reach its right edge, last={last}"
    );

    let third = dashes_of(systems[2]);
    assert!(!third.is_empty(), "system 3 carries the line to its stop");
    let opens = third[0].0;
    assert!(
        opens >= clef_right(systems[2]) && opens < clef_right(systems[2]) + 2.0,
        "system 3's dashes should start at its music, past the clef, from={opens}"
    );
    assert!(
        third.last().unwrap().1 <= stop_head.x + 1e-3,
        "system 3's dashes should end at the stop"
    );
}

/// [`trill_line_across_systems_score`], but the `tr` is placed below (not
/// left at the default above) and the spanner's `from`/`to` order follows
/// `reverse`: forward names bar 1's G4 first as the octave line's own
/// `reversible_octave_line_score` does; reversed names bar 3's C5 first.
///
/// Below matters here, not the default every line without a placed `tr`
/// would draw anyway: a reversed line whose side still read the raw
/// `spanner.from` (here the un-ornamented C5, which falls back to above)
/// would draw on the wrong side of the staff, and this fixture is built so
/// that mistake shows up as a difference the comparison test below can see.
fn trill_line_across_systems_score_below(reverse: bool) -> Score {
    let mut score = trill_line_across_systems_score();
    let Event::Chord(g4) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("bar 1 opens with the tr'd G4");
    };
    g4.ornament = Some(Ornament {
        placement: Some(Placement::Below),
        ..Ornament::new(OrnamentKind::Trill)
    });
    score.parts[0].spanners.clear();
    let (from, to) = if reverse {
        ((0, 2, 0, 1), (0, 0, 0, 0))
    } else {
        ((0, 0, 0, 0), (0, 2, 0, 1))
    };
    span(&mut score, SpannerKind::TrillLine, from, to);
    score
}

/// The source may name a trill line's later end first, as
/// `a_reversed_octave_line_draws_like_the_forward_one` tests for the octave
/// line; the wiggles drawn across a system break should not notice, even
/// though both the raw `starts` flag `collect_trill_anchors` reads from the
/// spanner and the raw `from` `trill_side` reads are only correct for a
/// forward line and have to be corrected for this one.
#[test]
fn a_reversed_trill_line_draws_like_the_forward_one() {
    let font = font_or_skip!();
    let marks_of = |reverse| {
        let score = trill_line_across_systems_score_below(reverse);
        let layout = engrave(
            &score,
            &font,
            &NominalText,
            &one_measure_per_system_options(),
        );
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.role() == MarkRole::TrillLine)
            .map(|mark| mark.kind.clone())
            .collect::<Vec<_>>()
    };
    let forward = marks_of(false);
    let reversed = marks_of(true);
    assert_eq!(
        forward, reversed,
        "the spanner's from/to order should not change where the line is drawn"
    );
    assert!(
        !forward.is_empty(),
        "the line should still draw something to compare"
    );
}

/// A rolled chord with no arrow, one rolled up and one down (the up chord
/// carries an accidental to clear), a `Together` chord, and on the lower
/// staff a plain roll plus one shifted onto the upper staff.
fn arpeggio_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;

    let mut voice = Voice::new(1);

    let mut none_roll = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    none_roll.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    none_roll.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    none_roll.arpeggio = Some(Arpeggio::Rolled { direction: None });
    voice.events.push(Event::Chord(none_roll));

    let mut up_roll = Chord::single(Pitch::new(Step::F, 1, 4), Duration::new(NoteValue::Quarter));
    up_roll.notes[0].accidental = Some(Accidental::Sharp);
    up_roll.notes.push(Note::new(Pitch::new(Step::A, 0, 4)));
    up_roll.notes.push(Note::new(Pitch::new(Step::D, 0, 5)));
    up_roll.arpeggio = Some(Arpeggio::Rolled {
        direction: Some(RollDirection::Up),
    });
    voice.events.push(Event::Chord(up_roll));

    let mut down_roll = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    down_roll.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    down_roll.notes.push(Note::new(Pitch::new(Step::G, 0, 5)));
    down_roll.arpeggio = Some(Arpeggio::Rolled {
        direction: Some(RollDirection::Down),
    });
    voice.events.push(Event::Chord(down_roll));

    let mut together = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Quarter));
    together.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    together.arpeggio = Some(Arpeggio::Together);
    voice.events.push(Event::Chord(together));

    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut voice = Voice::new(1);

    let mut plain_roll =
        Chord::single(Pitch::new(Step::C, 0, 3), Duration::new(NoteValue::Quarter));
    plain_roll.notes.push(Note::new(Pitch::new(Step::G, 0, 3)));
    plain_roll.arpeggio = Some(Arpeggio::Rolled { direction: None });
    voice.events.push(Event::Chord(plain_roll));

    // Pitched within the treble staff it shifts onto, rather than the bass
    // staff it is written on, so the collision with `up_roll` at the same
    // onset is visible rather than sitting far below the staff.
    let mut shifted_roll =
        Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Quarter));
    shifted_roll
        .notes
        .push(Note::new(Pitch::new(Step::B, 0, 4)));
    shifted_roll.staff_shift = -1;
    shifted_roll.arpeggio = Some(Arpeggio::Rolled { direction: None });
    voice.events.push(Event::Chord(shifted_roll));

    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    lower.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// Every `Arpeggio` mark sourced by `chord.id`, wherever on `staff` they were
/// drawn.
fn arpeggio_marks_of<'a>(staff: &'a StaffLayout, chord: &Chord) -> Vec<&'a Mark> {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| {
            mark.role() == MarkRole::Arpeggio
                && mark.source == Some(Source::attached(chord.id, Attached::Arpeggio, 0))
        })
        .collect()
}

/// The left edge a rolled chord's line, or a `Together` bracket, has to stand
/// clear of: the chord's accidentals when it has any, otherwise its
/// noteheads.
fn chord_left_edge(staff: &StaffLayout, chord: &Chord, metrics: &Metrics) -> f32 {
    let mut edges: Vec<f32> = chord
        .notes
        .iter()
        .filter_map(|note| note.accidental.map(|_| note.id))
        .map(|id| bounds(mark_of(staff, MarkRole::Accidental, id), metrics).left)
        .collect();
    if edges.is_empty() {
        edges = chord
            .notes
            .iter()
            .map(|note| bounds(mark_of(staff, MarkRole::Notehead, note.id), metrics).left)
            .collect();
    }
    edges.into_iter().fold(f32::MAX, f32::min)
}

#[test]
fn arpeggios_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = arpeggio_score();
    score.assign_ids();
    check("arpeggios", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);

    let none_roll = chord_at(&score, 0, 0, 0, 0);
    let up_roll = chord_at(&score, 0, 0, 0, 1);
    let down_roll = chord_at(&score, 0, 0, 0, 2);
    let together = chord_at(&score, 0, 0, 0, 3);
    let plain_roll = chord_at(&score, 1, 0, 0, 0);
    let shifted_roll = chord_at(&score, 1, 0, 0, 1);

    for chord in [none_roll, up_roll, down_roll, together] {
        let marks = arpeggio_marks_of(upper, chord);
        assert!(
            !marks.is_empty(),
            "no arpeggio mark for chord {}",
            chord.id.number()
        );
        let left_edge = chord_left_edge(upper, chord, &metrics);
        for mark in &marks {
            assert_eq!(
                mark.source,
                Some(Source::attached(chord.id, Attached::Arpeggio, 0))
            );
            assert!(
                bounds(mark, &metrics).right < left_edge,
                "an arpeggio mark should stand left of the chord's accidentals or noteheads"
            );
        }
    }

    // The wiggle covers at least the span between the outermost heads.
    let lowest_y = notehead_position(upper, none_roll.notes[0].id).y;
    let highest_y = notehead_position(upper, none_roll.notes[2].id).y;
    let marks = arpeggio_marks_of(upper, none_roll);
    let top = marks
        .iter()
        .map(|mark| bounds(mark, &metrics).top)
        .fold(f32::MAX, f32::min);
    let bottom = marks
        .iter()
        .map(|mark| bounds(mark, &metrics).bottom)
        .fold(f32::MIN, f32::max);
    assert!(top <= highest_y, "the wiggle should reach the highest head");
    assert!(
        bottom >= lowest_y,
        "the wiggle should reach the lowest head"
    );

    // The arrow glyph replaces the end of the wiggle the roll points to.
    let up_marks = arpeggio_marks_of(upper, up_roll);
    let topmost = up_marks
        .iter()
        .min_by(|a, b| {
            bounds(a, &metrics)
                .top
                .partial_cmp(&bounds(b, &metrics).top)
                .unwrap()
        })
        .expect("the up roll drew nothing");
    assert_eq!(glyph_name(topmost), "wiggleArpeggiatoUpArrow");

    let down_marks = arpeggio_marks_of(upper, down_roll);
    let bottommost = down_marks
        .iter()
        .max_by(|a, b| {
            bounds(a, &metrics)
                .bottom
                .partial_cmp(&bounds(b, &metrics).bottom)
                .unwrap()
        })
        .expect("the down roll drew nothing");
    assert_eq!(glyph_name(bottommost), "wiggleArpeggiatoDownArrow");

    // A `Together` chord draws its bracket as lines, never a glyph.
    let together_marks = arpeggio_marks_of(upper, together);
    assert_eq!(together_marks.len(), 3, "a bracket is three lines");
    for mark in &together_marks {
        assert!(
            matches!(mark.kind, MarkKind::Line(_)),
            "a `Together` chord should draw no glyph"
        );
    }

    // Every wiggle glyph is Bravura's horizontal segment stood upright by the
    // same quarter turn, whichever end of the roll it draws.
    for staff in [upper, lower] {
        for measure in &staff.measures {
            for mark in &measure.marks {
                if mark.role() != MarkRole::Arpeggio {
                    continue;
                }
                if let MarkKind::Glyph(glyph) = &mark.kind {
                    assert_eq!(
                        glyph.rotation, 1,
                        "an arpeggio glyph should be turned a quarter upright"
                    );
                }
            }
        }
    }

    // The shifted chord's roll moved to the upper staff along with it, read
    // through that staff's clef like the rest of its marks, and its wiggle
    // still brackets the chord's own heads there.
    let shifted_marks = arpeggio_marks_of(upper, shifted_roll);
    assert!(
        !shifted_marks.is_empty(),
        "the shifted chord's arpeggio should be drawn on the staff it moved to"
    );
    let shifted_e4 = notehead_position(upper, shifted_roll.notes[0].id).y;
    let shifted_b4 = notehead_position(upper, shifted_roll.notes[1].id).y;
    let shifted_top = shifted_marks
        .iter()
        .map(|mark| bounds(mark, &metrics).top)
        .fold(f32::MAX, f32::min);
    let shifted_bottom = shifted_marks
        .iter()
        .map(|mark| bounds(mark, &metrics).bottom)
        .fold(f32::MIN, f32::max);
    assert!(
        shifted_top <= shifted_e4.min(shifted_b4),
        "the shifted chord's wiggle should reach its highest head"
    );
    assert!(
        shifted_bottom >= shifted_e4.max(shifted_b4),
        "the shifted chord's wiggle should reach its lowest head"
    );
    assert!(
        shifted_marks
            .iter()
            .all(|mark| bounds(mark, &metrics).bottom < lower.top),
        "the shifted chord's arpeggio should sit with the staff it moved to, not the one it left"
    );
    assert!(
        lower.measures[0]
            .marks
            .iter()
            .all(|mark| !(mark.role() == MarkRole::Arpeggio
                && mark.source == Some(Source::new(shifted_roll.id)))),
        "the shifted chord's arpeggio should have moved off the lower staff"
    );

    // A plain roll with no accidental measures from its notehead instead.
    let plain_marks = arpeggio_marks_of(lower, plain_roll);
    assert!(!plain_marks.is_empty());
}

fn tremolo_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Half));
    g4.tremolo = Some(Tremolo::single(3));
    voice.events.push(Event::Chord(g4));
    let mut d5 = Chord::single(Pitch::new(Step::D, 0, 5), Duration::new(NoteValue::Half));
    d5.tremolo = Some(Tremolo::single(1));
    voice.events.push(Event::Chord(d5));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Whole));
    c5.tremolo = Some(Tremolo::single(3));
    voice.events.push(Event::Chord(c5));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    let mut voice = Voice::new(1);
    let mut e4 = Chord::single(Pitch::new(Step::E, 0, 4), Duration::new(NoteValue::Whole));
    e4.tremolo = Some(Tremolo::single(2));
    voice.events.push(Event::Chord(e4));
    bar3.voices.push(voice);

    let mut bar4 = Measure::new(4);
    bar4.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    chord.tremolo = Some(Tremolo::single(7));
    voice.events.push(Event::Chord(chord));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    bar4.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Timpani".into()),
            staves: vec![Staff::new(vec![bar1, bar2, bar3, bar4])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

#[test]
fn tremolos_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = tremolo_score();
    score.assign_ids();
    check("tremolos", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let staff = &system.staves[0];

    let g4 = chord_at(&score, 0, 0, 0, 0);
    let d5 = chord_at(&score, 0, 0, 0, 1);
    let c5 = chord_at(&score, 0, 1, 0, 0);
    let e4 = chord_at(&score, 0, 2, 0, 0);
    let chord4 = chord_at(&score, 0, 3, 0, 0);

    let expected = [
        (g4, "tremolo3"),
        (d5, "tremolo1"),
        (c5, "tremolo3"),
        (e4, "tremolo2"),
        (chord4, "tremolo5"),
    ];
    for (chord, glyph) in expected {
        let mark = mark_of(staff, MarkRole::Tremolo, chord.id);
        assert_eq!(
            mark.source,
            Some(Source::attached(chord.id, Attached::Tremolo, 0))
        );
        assert_eq!(
            glyph_name(mark),
            glyph,
            "wrong glyph for {}",
            chord.id.number()
        );
    }

    // The stemmed half's strokes sit on the stem's own centre line, between
    // its notehead and the stem tip.
    let g4_mark = mark_of(staff, MarkRole::Tremolo, g4.id);
    let g4_stem = mark_of(staff, MarkRole::Stem, g4.id);
    let (g4_x, g4_y) = match &g4_mark.kind {
        MarkKind::Glyph(glyph) => (glyph.position.x, glyph.position.y),
        _ => panic!("expected a glyph mark"),
    };
    let (stem_x, stem_top, stem_bottom) = match &g4_stem.kind {
        MarkKind::Line(line) => (
            line.from.x,
            line.from.y.min(line.to.y),
            line.from.y.max(line.to.y),
        ),
        _ => panic!("expected a line mark"),
    };
    assert!(
        (g4_x - stem_x).abs() < 0.01,
        "the tremolo should centre on the stem's own line"
    );
    assert!(
        g4_y > stem_top && g4_y < stem_bottom,
        "the tremolo should sit between the notehead and the stem tip"
    );

    // The stemless wholes are drawn on the side an automatic stem would
    // point: C5 is above the middle line so the strokes fall below it, E4 is
    // below the middle line so they fall above it.
    let c5_head = notehead_position(staff, c5.notes[0].id).y;
    let c5_mark = mark_of(staff, MarkRole::Tremolo, c5.id);
    assert!(
        bounds(c5_mark, &metrics).top > c5_head,
        "C5's tremolo should sit below its notehead"
    );

    let e4_head = notehead_position(staff, e4.notes[0].id).y;
    let e4_mark = mark_of(staff, MarkRole::Tremolo, e4.id);
    assert!(
        bounds(e4_mark, &metrics).bottom < e4_head,
        "E4's tremolo should sit above its notehead"
    );
}

/// A two-chord tremolo of stemmed values (quarter and half), plus a broken
/// pair that falls back to a single-note glyph.
fn tremolo_pair_score() -> Score {
    let paired_half = || Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let paired_quarter = || Duration::new(NoteValue::Quarter).with_tuplet(TREMOLO_PAIR_RATIO);

    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut g4 = Chord::single(Pitch::new(Step::G, 0, 4), paired_half());
    g4.tremolo = Some(Tremolo::alternating(3));
    voice.events.push(Event::Chord(g4));
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 5),
        paired_half(),
    )));
    let mut d5 = Chord::single(Pitch::new(Step::D, 0, 5), paired_half());
    d5.tremolo = Some(Tremolo::alternating(1));
    d5.tuplet_start = true;
    voice.events.push(Event::Chord(d5));
    let mut a4 = Chord::single(Pitch::new(Step::A, 0, 4), paired_half());
    a4.tuplet_stop = true;
    voice.events.push(Event::Chord(a4));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    let mut voice = Voice::new(1);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired_quarter());
    first.notes.push(Note::new(Pitch::new(Step::C, 0, 5)));
    first.tremolo = Some(Tremolo::alternating(2));
    voice.events.push(Event::Chord(first));
    let mut second = Chord::single(Pitch::new(Step::E, 0, 4), paired_quarter());
    second.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    voice.events.push(Event::Chord(second));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    bar2.voices.push(voice);

    let mut bar3 = Measure::new(3);
    bar3.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut broken = Chord::single(Pitch::new(Step::G, 0, 4), paired_half());
    broken.tremolo = Some(Tremolo::alternating(3));
    voice.events.push(Event::Chord(broken));
    voice.events.push(Event::Rest(Rest::new(paired_half())));
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    bar3.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(vec![bar1, bar2, bar3])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

#[test]
fn tremolo_pairs_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = tremolo_pair_score();
    score.assign_ids();
    check("tremolo_pairs", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let staff = &system.staves[0];

    // A clearance of 0.5 space either side of the bar, mirroring the
    // engraver's own `TREMOLO_STEM_CLEARANCE`.
    const CLEARANCE: f32 = 0.5;

    let g4 = chord_at(&score, 0, 0, 0, 0);
    let c5 = chord_at(&score, 0, 0, 0, 1);
    let d5 = chord_at(&score, 0, 0, 0, 2);
    let a4 = chord_at(&score, 0, 0, 0, 3);
    let pair_a = chord_at(&score, 0, 1, 0, 0);
    let pair_b = chord_at(&score, 0, 1, 0, 1);
    let broken = chord_at(&score, 0, 2, 0, 0);

    for (first, second, strokes) in [(g4, c5, 3u8), (d5, a4, 1u8), (pair_a, pair_b, 2u8)] {
        let bars = marks_of(staff, MarkRole::Tremolo, first.id);
        assert_eq!(
            bars.len(),
            strokes as usize,
            "wrong bar count for chord {}",
            first.id.number()
        );
        for bar in &bars {
            assert!(
                matches!(bar.kind, MarkKind::Path(_)),
                "a two-chord tremolo draws bars, not a glyph"
            );
        }
        assert!(
            marks_of(staff, MarkRole::Tremolo, second.id).is_empty(),
            "the second chord of a pair carries no tremolo mark of its own"
        );

        let first_stem = mark_of(staff, MarkRole::Stem, first.id);
        let second_stem = mark_of(staff, MarkRole::Stem, second.id);
        let (MarkKind::Line(first_stem), MarkKind::Line(second_stem)) =
            (&first_stem.kind, &second_stem.kind)
        else {
            panic!("expected line marks for both stems");
        };
        let first_up = first_stem.to.y < first_stem.from.y;
        let second_up = second_stem.to.y < second_stem.from.y;
        assert_eq!(first_up, second_up, "a pair's stems share one direction");

        let (stem1_x, stem2_x) = (first_stem.from.x, second_stem.from.x);
        for bar in &bars {
            let rect = bounds(bar, &metrics);
            assert!(
                rect.left - stem1_x.min(stem2_x) >= CLEARANCE - 0.01,
                "a bar should clear the near stem by about {CLEARANCE} spaces"
            );
            assert!(
                stem1_x.max(stem2_x) - rect.right >= CLEARANCE - 0.01,
                "a bar should clear the far stem by about {CLEARANCE} spaces"
            );
        }
    }

    // A pair whose chords carry `tuplet_start`/`tuplet_stop` still draws no
    // bracket, and neither does the ordinary pair beside it.
    for measure in &staff.measures[0..2] {
        assert!(
            !measure
                .marks
                .iter()
                .any(|mark| mark.role() == MarkRole::Tuplet),
            "a two-chord tremolo pair draws no tuplet bracket"
        );
    }

    // The broken pair (its partner slot is a rest, not a chord) falls back to
    // a single-note glyph on the first chord.
    let fallback = mark_of(staff, MarkRole::Tremolo, broken.id);
    assert_eq!(glyph_name(fallback), "tremolo3");
}

/// A two-chord tremolo of stemless values (whole notes), on both staves of a
/// piano part, plus a bar left silent to confirm a plain rest still fills a
/// measure that lost its pair.
fn tremolo_pair_stemless_score() -> Score {
    let paired_whole = || Duration::new(NoteValue::Whole).with_tuplet(TREMOLO_PAIR_RATIO);

    let mut upper_first = Measure::new(1);
    upper_first.attributes.clef = Some(Clef::TREBLE);
    upper_first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut c4_c5 = Chord::single(Pitch::new(Step::C, 0, 4), paired_whole());
    c4_c5.notes.push(Note::new(Pitch::new(Step::C, 0, 5)));
    c4_c5.tremolo = Some(Tremolo::alternating(3));
    voice.events.push(Event::Chord(c4_c5));
    let mut g4_g5 = Chord::single(Pitch::new(Step::G, 0, 4), paired_whole());
    g4_g5.notes.push(Note::new(Pitch::new(Step::G, 0, 5)));
    voice.events.push(Event::Chord(g4_g5));
    upper_first.voices.push(voice);

    let mut upper_second = Measure::new(2);
    upper_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut e5 = Chord::single(Pitch::new(Step::E, 0, 5), paired_whole());
    e5.tremolo = Some(Tremolo::alternating(2));
    voice.events.push(Event::Chord(e5));
    voice.events.push(Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 5),
        paired_whole(),
    )));
    upper_second.voices.push(voice);

    let mut lower_first = Measure::new(1);
    lower_first.attributes.clef = Some(Clef::BASS);
    lower_first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    let mut c2_c3 = Chord::single(Pitch::new(Step::C, 0, 2), paired_whole());
    c2_c3.notes.push(Note::new(Pitch::new(Step::C, 0, 3)));
    c2_c3.tremolo = Some(Tremolo::alternating(3));
    voice.events.push(Event::Chord(c2_c3));
    let mut g2_g3 = Chord::single(Pitch::new(Step::G, 0, 2), paired_whole());
    g2_g3.notes.push(Note::new(Pitch::new(Step::G, 0, 3)));
    voice.events.push(Event::Chord(g2_g3));
    lower_first.voices.push(voice);

    let mut lower_second = Measure::new(2);
    lower_second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    lower_second.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            abbreviation: None,
            staves: vec![
                Staff::new(vec![upper_first, upper_second]),
                Staff::new(vec![lower_first, lower_second]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    }
}

#[test]
fn stemless_tremolo_pairs_engrave_as_expected() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = tremolo_pair_stemless_score();
    score.assign_ids();
    check("tremolo_pairs_stemless", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (upper, lower) = (&system.staves[0], &system.staves[1]);

    // A clearance of 0.5 space either side of a bar, and a rise of at most 1
    // space, mirroring the engraver's own `TREMOLO_STEM_CLEARANCE` and
    // `TREMOLO_PAIR_MAX_RISE`.
    const CLEARANCE: f32 = 0.5;
    const MAX_RISE: f32 = 1.0;

    let pairs = [
        (
            upper,
            chord_at(&score, 0, 0, 0, 0),
            chord_at(&score, 0, 0, 0, 1),
            3u8,
        ),
        (
            upper,
            chord_at(&score, 0, 1, 0, 0),
            chord_at(&score, 0, 1, 0, 1),
            2u8,
        ),
        (
            lower,
            chord_at(&score, 1, 0, 0, 0),
            chord_at(&score, 1, 0, 0, 1),
            3u8,
        ),
    ];

    for (staff, first, second, strokes) in pairs {
        assert!(
            marks_of(staff, MarkRole::Stem, first.id).is_empty(),
            "a whole note draws no stem"
        );
        assert!(
            marks_of(staff, MarkRole::Stem, second.id).is_empty(),
            "a whole note draws no stem"
        );

        let bars = marks_of(staff, MarkRole::Tremolo, first.id);
        assert_eq!(
            bars.len(),
            strokes as usize,
            "wrong bar count for chord {}",
            first.id.number()
        );
        assert!(
            marks_of(staff, MarkRole::Tremolo, second.id).is_empty(),
            "the second chord of a pair carries no tremolo mark of its own"
        );

        // A chord's head column, whether it has one head or two, spans from
        // its lowest note's y to its highest.
        let head_column = |chord: &Chord| -> (f32, f32) {
            let ys: Vec<f32> = chord
                .notes
                .iter()
                .map(|note| notehead_position(staff, note.id).y)
                .collect();
            let top = ys.iter().cloned().fold(f32::MAX, f32::min);
            let bottom = ys.iter().cloned().fold(f32::MIN, f32::max);
            (top, bottom)
        };

        let head_width = metrics.width("noteheadWhole");
        let head1_right = notehead_position(staff, first.notes[0].id).x + head_width;
        let head2_left = notehead_position(staff, second.notes[0].id).x;

        let (top1, bottom1) = head_column(first);
        let (top2, bottom2) = head_column(second);
        let mean_center = ((top1 + bottom1) * 0.5 + (top2 + bottom2) * 0.5) * 0.5;

        let mut bar_centers = Vec::new();
        for bar in &bars {
            let rect = bounds(bar, &metrics);
            assert!(
                rect.left - head1_right >= CLEARANCE - 0.01,
                "a bar should clear the first chord's heads by about {CLEARANCE} spaces"
            );
            assert!(
                head2_left - rect.right >= CLEARANCE - 0.01,
                "a bar should clear the second chord's heads by about {CLEARANCE} spaces"
            );

            let MarkKind::Path(path) = &bar.kind else {
                panic!("expected a path mark");
            };
            let points: Vec<Point> = path
                .path
                .commands
                .iter()
                .filter_map(|command| match command {
                    PathCommand::MoveTo(point) | PathCommand::LineTo(point) => Some(*point),
                    _ => None,
                })
                .collect();
            // The first two points are the bar's top edge, unaffected by its
            // own thickness, so their rise is the centre line's own rise.
            let (top_start, top_end) = (points[0], points[1]);
            assert!(
                (top_end.y - top_start.y).abs() <= MAX_RISE + 0.01,
                "a bar should not rise more than {MAX_RISE} spaces over its span"
            );
            // The bar's own vertical centre (its four corners' mean), rather
            // than its top edge alone, so each bar's own thickness cancels
            // out of the stack's average the same way its stacking offset does.
            bar_centers.push(points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32);
        }

        // Every bar's offset from the centre line is symmetric about it, so
        // averaging their own centres cancels the offsets and leaves the
        // centre line's own value at the stack's horizontal midpoint.
        let stack_center = bar_centers.iter().sum::<f32>() / bar_centers.len() as f32;
        assert!(
            (stack_center - mean_center).abs() < 0.05,
            "the bar stack should centre on the mean of the two head columns: \
             stack {stack_center}, mean {mean_center}"
        );
    }
}

fn plain_harmony(root: HarmonyNote, kind: ChordKind, bass: Option<HarmonyNote>) -> Harmony {
    Harmony {
        root,
        kind,
        text: None,
        bass,
        degrees: Vec::new(),
    }
}

/// A words direction above a chord name, and a second chord name with a
/// printed degree, in one bar; a chord name with a bass note alone in the
/// next. Exercises the row the chord names take nearest the staff and the
/// runs each is drawn from.
fn chord_names_score() -> Score {
    let mut bar1 = Measure::new(1);
    bar1.attributes.clef = Some(Clef::TREBLE);
    bar1.attributes.time = Some(TimeSignature::new(4, 4));

    let mut voice = Voice::new(1);

    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    c5.directions = vec![
        Direction {
            kind: DirectionKind::Harmony(plain_harmony(
                HarmonyNote {
                    step: Step::C,
                    alter: 0,
                },
                ChordKind::Major,
                None,
            )),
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
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
    ];
    voice.events.push(Event::Chord(c5));

    voice.events.push(note(Step::E, 5, NoteValue::Quarter));

    let mut g5 = Chord::single(Pitch::new(Step::G, 0, 5), Duration::new(NoteValue::Quarter));
    let mut g7_flat9 = plain_harmony(
        HarmonyNote {
            step: Step::G,
            alter: 0,
        },
        ChordKind::Dominant,
        None,
    );
    g7_flat9.degrees.push(Degree {
        value: 9,
        alter: -1,
        kind: DegreeKind::Add,
        printed: true,
    });
    g5.directions = vec![Direction {
        kind: DirectionKind::Harmony(g7_flat9),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    }];
    voice.events.push(Event::Chord(g5));

    voice.events.push(note(Step::C, 6, NoteValue::Quarter));
    bar1.voices.push(voice);

    let mut bar2 = Measure::new(2);
    bar2.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    let mut c5_whole = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Whole));
    c5_whole.directions = vec![Direction {
        kind: DirectionKind::Harmony(plain_harmony(
            HarmonyNote {
                step: Step::B,
                alter: -1,
            },
            ChordKind::MajorSeventh,
            Some(HarmonyNote {
                step: Step::D,
                alter: 0,
            }),
        )),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    }];
    voice.events.push(Event::Chord(c5_whole));
    bar2.voices.push(voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![Staff::new(vec![bar1, bar2])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

/// The text mark of `content` drawn anywhere in `system`.
fn text_in_system<'a>(
    system: &'a SystemLayout,
    content: &str,
) -> &'a otofu_engrave::layout::TextMark {
    system
        .marks()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == content => Some(text),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no text mark says {content:?}"))
}

#[test]
fn chord_names_engrave_as_expected() {
    let font = font_or_skip!();
    let mut score = chord_names_score();
    score.assign_ids();
    check("chord_names", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];

    let c5 = chord_at(&score, 0, 0, 0, 0);
    let g5 = chord_at(&score, 0, 0, 0, 2);
    let c5_whole = chord_at(&score, 0, 1, 0, 0);

    let chord_symbols: Vec<&Mark> = system
        .marks()
        .filter(|mark| mark.role() == MarkRole::ChordSymbol)
        .collect();
    assert!(!chord_symbols.is_empty(), "premise: chord names are drawn");
    for mark in &chord_symbols {
        let source = mark
            .source
            .expect("a chord symbol should name the event its direction hangs on");
        assert!(
            [c5.id, g5.id, c5_whole.id].contains(&source.id),
            "a chord symbol should be sourced by one of the events carrying a Harmony direction"
        );
    }

    // The chord name on C5 starts where a words direction on the same event
    // would, since both are left-aligned on the event's own x.
    let c_chord_name = chord_symbols
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text)
                if mark.source == Some(Source::attached(c5.id, Attached::Direction, 0)) =>
            {
                Some(text)
            }
            _ => None,
        })
        .expect("the C chord name is a text mark");
    let dolce = text_in_system(system, "dolce");
    assert!(
        (c_chord_name.position.x - dolce.position.x).abs() < 1e-4,
        "the chord name and the words direction above it should share an x"
    );

    // Chord names sit nearest the staff, so the words direction above them is
    // lifted clear of the chord-name row's ink. The tallest ink is the flat of
    // B♭, set at the root's size. A chord-name flat stands 1.15 cap heights
    // tall, so at the words' size of 1.7 it rises 1.15 * 1.7 = 1.955 (its top
    // is 0.004 of 3.004 below that, within the tolerance), above the letters'
    // 1.7. The flat in G7(♭9) is smaller and the suffix text no taller than the
    // letters, so the suffix adds nothing to the row. The gap between the rows
    // is kept between that ink and dolce's descent (0.3 of its 1.7 size in the
    // nominal text metrics).
    const ROOT_FLAT_RISE: f32 = 1.15 * 1.7;
    const HARMONY_ROW_GAP: f32 = 0.5;
    const WORDS_DESCENT: f32 = 1.7 * 0.3;
    let lift = ROOT_FLAT_RISE + HARMONY_ROW_GAP + WORDS_DESCENT;
    assert!(
        (c_chord_name.position.y - dolce.position.y - lift).abs() < 0.01,
        "dolce's baseline should sit {lift} above the chord names' baseline: \
         chord name y {}, dolce y {}",
        c_chord_name.position.y,
        dolce.position.y
    );

    // How the suffix is set against the root: size factor and raise in root
    // cap heights, duplicated from the engraver. The root is set at the words'
    // size; a chord-name glyph is scaled so a flat, 3.004 staff spaces tall in
    // Bravura, stands 1.15 cap heights of its text.
    const HARMONY_SIZE: f32 = 1.7;
    const FLAT_HEIGHT: f32 = 3.004;
    const CHORD_ACCIDENTAL_HEIGHT: f32 = 1.15;
    const QUALITY_SCALE: f32 = 0.89;
    const QUALITY_RAISE: f32 = 0.0;
    const EXTENSION_SCALE: f32 = 0.89;
    const EXTENSION_RAISE: f32 = 0.0;
    const BASS_SCALE: f32 = 1.0;
    const BASS_RAISE: f32 = 0.0;
    let baseline = c_chord_name.position.y;
    let b_flat_marks: Vec<&Mark> = chord_symbols
        .iter()
        .filter(|mark| mark.source == Some(Source::attached(c5_whole.id, Attached::Direction, 0)))
        .copied()
        .collect();
    let b_flat_text = |content: &str| {
        b_flat_marks
            .iter()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if text.content == content => Some(text),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the B♭maj7/D name draws {content:?}"))
    };
    let root = b_flat_text("B");
    assert!((root.size - HARMONY_SIZE).abs() < 1e-4);
    assert!((root.position.y - baseline).abs() < 1e-4);
    let quality = b_flat_text("maj");
    assert!((quality.size - HARMONY_SIZE * QUALITY_SCALE).abs() < 1e-4);
    assert!((quality.position.y - (baseline - HARMONY_SIZE * QUALITY_RAISE)).abs() < 1e-4);
    let extension = b_flat_text("7");
    assert!((extension.size - HARMONY_SIZE * EXTENSION_SCALE).abs() < 1e-4);
    assert!((extension.position.y - (baseline - HARMONY_SIZE * EXTENSION_RAISE)).abs() < 1e-4);
    let bass = b_flat_text("/D");
    assert!((bass.size - HARMONY_SIZE * BASS_SCALE).abs() < 1e-4);
    assert!((bass.position.y - (baseline - HARMONY_SIZE * BASS_RAISE)).abs() < 1e-4);

    // The flat before the ninth in G7(♭9) is a glyph mark strictly between the
    // two text runs it splits, set at the extension's scale.
    let g7_marks: Vec<&Mark> = chord_symbols
        .iter()
        .filter(|mark| mark.source == Some(Source::attached(g5.id, Attached::Direction, 0)))
        .copied()
        .collect();
    let flat = g7_marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.glyph == "csymAccidentalFlat" => Some(glyph),
            _ => None,
        })
        .expect("the flat before the ninth is drawn");
    assert!(
        (flat.scale - HARMONY_SIZE * EXTENSION_SCALE * CHORD_ACCIDENTAL_HEIGHT / FLAT_HEIGHT).abs()
            < 1e-4
    );
    let before = g7_marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "7(" => Some(text),
            _ => None,
        })
        .expect("the 7( run is drawn");
    let after = g7_marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "9)" => Some(text),
            _ => None,
        })
        .expect("the 9) run is drawn");
    assert!(
        flat.position.x > before.position.x && flat.position.x < after.position.x,
        "the flat should lie strictly between the 7( and 9) runs: flat {}, before {}, after {}",
        flat.position.x,
        before.position.x,
        after.position.x
    );
}

/// A held whole note on the upper staff of a piano part, carrying three chord
/// names: one at its own onset, one landing exactly on a column the lower
/// staff created, and one falling between two of the lower staff's columns.
/// Exercises the offset rule that places a chord name away from the event it
/// hangs on.
fn chord_names_between_notes_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    upper.right_barline = Barline::Final;
    let mut upper_voice = Voice::new(1);
    let mut c5 = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Whole));
    c5.directions = vec![
        Direction {
            kind: DirectionKind::Harmony(plain_harmony(
                HarmonyNote {
                    step: Step::C,
                    alter: 0,
                },
                ChordKind::Major,
                None,
            )),
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        },
        Direction {
            kind: DirectionKind::Harmony(plain_harmony(
                HarmonyNote {
                    step: Step::G,
                    alter: 0,
                },
                ChordKind::Major,
                None,
            )),
            placement: None,
            source_height: None,
            offset: Beats::new(3, 8),
            shift: 0,
            align: None,
        },
        Direction {
            kind: DirectionKind::Harmony(plain_harmony(
                HarmonyNote {
                    step: Step::F,
                    alter: 0,
                },
                ChordKind::Major,
                None,
            )),
            placement: None,
            source_height: None,
            offset: Beats::new(1, 2),
            shift: 0,
            align: None,
        },
    ];
    upper_voice.events.push(Event::Chord(c5));
    upper.voices.push(upper_voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    lower.right_barline = Barline::Final;
    let mut lower_voice = Voice::new(5);
    lower_voice
        .events
        .push(note(Step::C, 3, NoteValue::Quarter));
    lower_voice
        .events
        .push(note(Step::E, 3, NoteValue::Quarter));
    lower_voice
        .events
        .push(note(Step::G, 3, NoteValue::Quarter));
    lower_voice
        .events
        .push(note(Step::C, 4, NoteValue::Quarter));
    lower.voices.push(lower_voice);

    Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![Staff::new(vec![upper]), Staff::new(vec![lower])],
            ..Part::default()
        }],
        ..Score::default()
    }
}

#[test]
fn chord_names_between_notes_engrave_as_expected() {
    let font = font_or_skip!();
    let mut score = chord_names_between_notes_score();
    score.assign_ids();
    check("chord_names_between_notes", &score, &font);

    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];

    let c5 = chord_at(&score, 0, 0, 0, 0);

    let chord_symbol = |source: Source| -> &otofu_engrave::layout::TextMark {
        system
            .marks()
            .find_map(|mark| match &mark.kind {
                MarkKind::Text(text) if mark.source == Some(source) => Some(text),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no chord symbol text sourced by {source:?}"))
    };

    let c_mark = chord_symbol(Source::attached(c5.id, Attached::Direction, 0));
    let g_mark = chord_symbol(Source::attached(c5.id, Attached::Direction, 1));
    let f_mark = chord_symbol(Source::attached(c5.id, Attached::Direction, 2));

    // The upper staff has no note of its own at onset 1/4 or 1/2: those
    // columns exist in its own layout only because the lower staff's quarters
    // put them into the system's shared column plan. Reading them from the
    // upper staff's own `MeasureLayout` (rather than from the lower staff's
    // actual noteheads) is what makes this a cross-staff check of the offset
    // rule: the two staves reprint their clef and key at different widths, so
    // the same onset lands at a slightly different x on each staff.
    let columns = &system.staves[0].measures[0].columns;
    let column_x = |onset: Beats| -> f32 {
        columns
            .iter()
            .find(|column| column.onset == onset)
            .unwrap_or_else(|| panic!("no column at onset {onset:?}"))
            .x
    };
    let c_column = column_x(Beats::from_integer(0));
    let e3_column = column_x(Beats::new(1, 4));
    let g3_column = column_x(Beats::new(1, 2));

    assert!(
        (c_mark.position.x - c_column).abs() < 1e-4,
        "a zero offset should keep the chord name at the x a words direction on the note \
         would get: chord name x {}, column x {}",
        c_mark.position.x,
        c_column
    );
    assert!(
        (f_mark.position.x - g3_column).abs() < 1e-4,
        "an offset landing exactly on another staff's column should take that column's x: \
         chord name x {}, column x {}",
        f_mark.position.x,
        g3_column
    );
    let (low, high) = if e3_column < g3_column {
        (e3_column, g3_column)
    } else {
        (g3_column, e3_column)
    };
    assert!(
        g_mark.position.x > low && g_mark.position.x < high,
        "an offset landing between two columns should interpolate strictly between them: \
         chord name x {}, E3 column {}, G3 column {}",
        g_mark.position.x,
        e3_column,
        g3_column
    );
    assert!(
        (c_mark.position.y - g_mark.position.y).abs() < 1e-4
            && (c_mark.position.y - f_mark.position.y).abs() < 1e-4,
        "all three chord names should share one baseline: C {}, G {}, F {}",
        c_mark.position.y,
        g_mark.position.y,
        f_mark.position.y
    );
}

/// Every fixture in this file that between them draw one of each mark role.
///
/// The point of the list is coverage: a mark whose role no fixture reaches is
/// a mark nothing here can say is named correctly, so the test below insists
/// every role appears.
fn identified_scores() -> Vec<(&'static str, Score)> {
    let mut scores = vec![
        ("mixed", mixed_score()),
        ("beamed", beamed_score()),
        ("grand staff", grand_staff_score()),
        ("tuplet", tuplet_score()),
        ("song", song_score()),
        ("directions", direction_score()),
        ("words dashes", words_dashes_score()),
        ("words bracket", words_bracket_score()),
        ("slurs", slur_score()),
        ("grouped", grouped_score()),
        ("repeats", repeat_score()),
        ("graces", grace_score()),
        ("articulations", articulation_score()),
        ("many measures", many_measure_score()),
        ("tacet", tacet_score()),
        ("percussion", percussion_score()),
        ("clef change", mid_measure_clef_score()),
        ("cross-staff beams", cross_staff_score()),
        ("octave lines", octave_line_score()),
        ("fermatas", fermata_score()),
        ("ornaments", ornaments_score()),
        ("ornament accidentals", ornament_accidentals_score()),
        ("delayed turns", delayed_turns_score()),
        ("trill lines", trill_lines_score()),
        (
            "trill line across systems",
            trill_line_across_systems_score(),
        ),
        ("arpeggios", arpeggio_score()),
        ("tremolos", tremolo_score()),
        ("chord names", chord_names_score()),
        ("fingerings", fingering_score()),
        ("breath marks", breath_score()),
        ("glissandi", glissando_score()),
        ("segno and coda", segno_coda_score()),
    ];
    for (_, score) in &mut scores {
        score.assign_ids();
    }
    scores
}

/// The systemic barline joining a system's staves, which is the one mark with
/// nothing in the score to name: it is drawn because a system has more than
/// one staff, and a system is a fact about the page rather than about the
/// music.
fn unnamed(system: &SystemLayout) -> usize {
    system
        .marks
        .iter()
        .filter(|mark| mark.source.is_none() && mark.role() == MarkRole::Barline)
        .count()
}

#[test]
fn every_mark_says_what_in_the_score_it_draws() {
    let font = font_or_skip!();
    let mut seen: Vec<MarkRole> = Vec::new();

    for (name, score) in identified_scores() {
        let layout = engrave(&score, &font, &NominalText, &options());
        for page in &layout.pages {
            for mark in Layout::page_marks(page) {
                if !seen.contains(&mark.role()) {
                    seen.push(mark.role());
                }
                let Some(source) = mark.source else {
                    assert_eq!(
                        mark.role(),
                        MarkRole::Barline,
                        "a {:?} in {name} names nothing",
                        mark.role()
                    );
                    continue;
                };
                assert!(
                    score.locate(source.id).is_some(),
                    "a {:?} in {name} names id {}, which the score does not answer to",
                    mark.role(),
                    source.id.number()
                );
            }
            // Every mark that named nothing is one of those barlines, and
            // there is exactly one per system that has staves to join.
            let loose: usize = page.systems.iter().map(unnamed).sum();
            let joined = page
                .systems
                .iter()
                .filter(|system| system.staves.len() > 1)
                .count();
            assert_eq!(
                loose, joined,
                "unnamed marks in {name} beyond the systemic barlines"
            );
        }
    }

    let missing: Vec<MarkRole> = ALL_ROLES
        .iter()
        .copied()
        .filter(|role| !seen.contains(role))
        .collect();

    assert!(
        missing.is_empty(),
        "no fixture draws these, so nothing here says what they name: {missing:?}"
    );
}

/// Every role a mark can carry, so that the coverage check above fails when
/// one is added rather than passing over it in silence.
const ALL_ROLES: [MarkRole; 38] = [
    MarkRole::StaffLine,
    MarkRole::Clef,
    MarkRole::KeySignature,
    MarkRole::TimeSignature,
    MarkRole::Notehead,
    MarkRole::Accidental,
    MarkRole::AugmentationDot,
    MarkRole::Stem,
    MarkRole::Flag,
    MarkRole::Beam,
    MarkRole::LedgerLine,
    MarkRole::Rest,
    MarkRole::Barline,
    MarkRole::Brace,
    MarkRole::Bracket,
    MarkRole::Articulation,
    MarkRole::Fermata,
    MarkRole::Ornament,
    MarkRole::Arpeggio,
    MarkRole::Tremolo,
    MarkRole::Tie,
    MarkRole::Slur,
    MarkRole::Tuplet,
    MarkRole::Heading,
    MarkRole::MeasureNumber,
    MarkRole::PartName,
    MarkRole::GroupName,
    MarkRole::Lyric,
    MarkRole::Ending,
    MarkRole::Direction,
    MarkRole::Hairpin,
    MarkRole::Pedal,
    MarkRole::OctaveLine,
    MarkRole::ChordSymbol,
    MarkRole::TrillLine,
    MarkRole::Fingering,
    MarkRole::BreathMark,
    MarkRole::Glissando,
];

/// What the first mark with this role says it draws.
fn first_source(layout: &Layout, role: MarkRole) -> Source {
    layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .find(|mark| mark.role() == role)
        .unwrap_or_else(|| panic!("nothing drawn with role {role:?}"))
        .source
        .unwrap_or_else(|| panic!("the first {role:?} names nothing"))
}

/// One chord carrying a mark of every kind that has its own range of `nth`,
/// so a front end lighting one of them lights nothing else under the id.
#[test]
fn marks_on_one_chord_each_have_their_own_source() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);

    let mut chord = Chord::single(Pitch::new(Step::C, 0, 5), Duration::new(NoteValue::Quarter));
    chord.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
    chord.notes[0].fingering = Some(Fingering {
        text: "3".into(),
        placement: None,
    });
    chord.articulations = vec![Articulation::Staccato];
    chord.fermata = Some(Fermata::default());
    chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
    chord.arpeggio = Some(Arpeggio::Rolled { direction: None });
    chord.tremolo = Some(Tremolo::single(2));
    chord.lyrics.push(Lyric {
        number: 1,
        text: "la".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    });
    chord.directions.push(Direction {
        kind: DirectionKind::Dynamic("p".into()),
        placement: None,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    });
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(chord));
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    score.assign_ids();

    let layout = engrave(&score, &font, &NominalText, &options());
    let found = targets(&layout.pages[0], &metrics);
    let sources = |role: MarkRole| -> HashSet<Source> {
        found
            .iter()
            .filter(|target| target.role == role)
            .map(|target| target.source)
            .collect()
    };
    let roles = [
        MarkRole::Stem,
        MarkRole::Articulation,
        MarkRole::Fermata,
        MarkRole::Ornament,
        MarkRole::Arpeggio,
        MarkRole::Tremolo,
        MarkRole::Lyric,
        MarkRole::Direction,
    ];
    let sets: Vec<HashSet<Source>> = roles.iter().map(|&role| sources(role)).collect();
    for (role, set) in roles.iter().zip(&sets) {
        assert!(!set.is_empty(), "nothing drawn with role {role:?}");
    }
    for (a, first) in sets.iter().enumerate() {
        for (b, second) in sets.iter().enumerate().skip(a + 1) {
            assert!(
                first.is_disjoint(second),
                "{:?} and {:?} share a source",
                roles[a],
                roles[b]
            );
        }
    }
    let fingerings = sources(MarkRole::Fingering);
    assert!(!fingerings.is_empty(), "nothing drawn with role Fingering");
    let noteheads = sources(MarkRole::Notehead);
    assert!(!noteheads.is_empty(), "nothing drawn with role Notehead");
    assert!(fingerings.is_disjoint(&noteheads));
}

#[test]
fn a_mark_names_the_thing_it_is_drawn_for() {
    let font = font_or_skip!();

    let mut score = mixed_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &score.parts[0].staves[0];
    let first = &staff.measures[0];
    let chord = chord_at(&score, 0, 0, 0, 0);

    assert_eq!(
        first_source(&layout, MarkRole::Heading),
        Source::nth(score.info.id, ScoreInfo::TITLE)
    );
    assert_eq!(
        first_source(&layout, MarkRole::StaffLine),
        Source::new(staff.id)
    );
    // The clef and the key are the measure's attributes, which is what an edit
    // to either would name, rather than the staff they are drawn against.
    assert_eq!(first_source(&layout, MarkRole::Clef), Source::new(first.id));
    assert_eq!(
        first_source(&layout, MarkRole::KeySignature),
        Source::new(first.id)
    );
    assert_eq!(
        first_source(&layout, MarkRole::Barline),
        Source::new(first.id)
    );
    // A notehead and its dots are the note; the stem is the chord's, since one
    // is drawn however many notes there are.
    assert_eq!(
        first_source(&layout, MarkRole::Notehead),
        Source::new(chord.notes[0].id)
    );
    assert_eq!(
        first_source(&layout, MarkRole::AugmentationDot),
        Source::new(chord.notes[0].id)
    );
    assert_eq!(first_source(&layout, MarkRole::Stem), Source::new(chord.id));

    // Every accidental in the chord names its own note, which asking only for
    // the first would not show: they are drawn in stacking order rather than
    // in the order the notes stand in.
    let stacked = chord_at(&score, 0, 0, 0, 4);
    let mut accidentals: Vec<Source> = layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter(|mark| mark.role() == MarkRole::Accidental)
        .filter_map(|mark| mark.source)
        .collect();
    accidentals.sort_unstable_by_key(|source| source.id.number());
    assert_eq!(
        accidentals,
        vec![
            Source::new(stacked.notes[1].id),
            Source::new(stacked.notes[2].id),
        ]
    );
    let rest = match &score.parts[0].staves[0].measures[0].voices[0].events[1] {
        Event::Rest(rest) => rest.id,
        Event::Chord(_) => panic!("a rest was put there"),
    };
    assert_eq!(first_source(&layout, MarkRole::Rest), Source::new(rest));

    let mut score = beamed_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    // A beam is one mark over several chords, and the first of them names it.
    let beamed = chord_at(&score, 0, 0, 0, 0);
    assert_eq!(
        first_source(&layout, MarkRole::Beam),
        Source::new(beamed.id)
    );

    let mut score = grace_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    // A grace's notehead is its note, and its stem is the group's: one is
    // drawn however many notes are crushed in, and the group is what carries
    // the value a click on the stem would set. Gathered rather than taken
    // first, because the principal chord draws one of each too.
    let ornamented = chord_at(&score, 0, 0, 0, 0);
    let sources = |role: MarkRole| -> Vec<Source> {
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.role() == role)
            .filter_map(|mark| mark.source)
            .collect()
    };
    let group = ornamented.graces[0].id;
    let head = ornamented.graces[0].notes[0].id;
    assert!(sources(MarkRole::Notehead).contains(&Source::new(head)));
    assert!(
        sources(MarkRole::Stem).contains(&Source::new(group)),
        "a grace's stem should name the group, not one of its notes"
    );
    assert!(!sources(MarkRole::Stem).contains(&Source::new(head)));

    // `nth` is an index into the owner's own list, which is what the tests
    // below are for: the id alone cannot tell one of a chord's four directions
    // from another, and that is the half a click needs.
    let mut score = direction_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let marked = chord_at(&score, 0, 0, 0, 0);
    assert_eq!(
        first_source(&layout, MarkRole::Direction),
        Source::attached(marked.id, Attached::Direction, 0),
        "the words are the first direction written on the chord"
    );
    assert_eq!(
        first_source(&layout, MarkRole::Hairpin),
        Source::attached(marked.id, Attached::Direction, 2)
    );
    assert_eq!(
        first_source(&layout, MarkRole::Pedal),
        Source::attached(marked.id, Attached::Direction, 3)
    );

    let mut score = song_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    // The first syllable is verse one, so a source counting verses would read
    // one here and an index reads zero. It is an index.
    let sung = chord_at(&score, 0, 0, 0, 0);
    assert_eq!(sung.lyrics[0].number, 1, "the fixture stopped proving this");
    assert_eq!(
        first_source(&layout, MarkRole::Lyric),
        Source::attached(sung.id, Attached::Lyric, 0)
    );

    let mut score = articulation_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let accented = chord_at(&score, 0, 0, 0, 0);
    assert_eq!(
        first_source(&layout, MarkRole::Articulation),
        Source::attached(accented.id, Attached::Articulation, 0)
    );

    let mut score = grand_staff_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    assert_eq!(
        first_source(&layout, MarkRole::Tie),
        Source::new(score.parts[0].spanners[0].id)
    );

    let mut score = grouped_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    // Order is not asserted: the symbols are drawn a nesting level at a time,
    // so which group comes first is a fact about the page. What matters is
    // that each group's marks name that group and no other.
    let sources = |role: MarkRole| -> Vec<Source> {
        let mut found: Vec<Source> = layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter(|mark| mark.role() == role)
            .filter_map(|mark| mark.source)
            .collect();
        found.sort_unstable_by_key(|source| (source.id.number(), source.nth));
        found.dedup();
        found
    };
    let mut groups: Vec<Source> = score
        .groups
        .iter()
        .map(|group| Source::new(group.id))
        .collect();
    groups.sort_unstable_by_key(|source| source.id.number());
    assert_eq!(sources(MarkRole::Bracket), groups);
    assert_eq!(
        sources(MarkRole::GroupName),
        groups
            .iter()
            .map(|source| Source::nth(source.id, PartGroup::NAME))
            .collect::<Vec<_>>()
    );
    let mut parts: Vec<Source> = score
        .parts
        .iter()
        .map(|part| Source::nth(part.id, Part::NAME))
        .collect();
    parts.sort_unstable_by_key(|source| source.id.number());
    assert_eq!(sources(MarkRole::PartName), parts);
    // The brace over a piano's two staves is the part's, not a group's: no
    // group in this score covers exactly that part.
    assert_eq!(
        first_source(&layout, MarkRole::Brace),
        Source::new(score.parts[5].id)
    );

    let mut score = slur_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    assert_eq!(
        first_source(&layout, MarkRole::Slur),
        Source::new(score.parts[0].spanners[0].id)
    );
}

/// The first mark with this role, anywhere on the page.
fn first_mark(layout: &Layout, role: MarkRole) -> &Mark {
    layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .find(|mark| mark.role() == role)
        .unwrap_or_else(|| panic!("nothing drawn with role {role:?}"))
}

fn middle(rect: Rect) -> Point {
    Point::new(
        0.5 * (rect.left + rect.right),
        0.5 * (rect.top + rect.bottom),
    )
}

#[test]
fn a_click_lands_on_what_it_looks_like_it_is_on() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);

    let mut score = mixed_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let page = &layout.pages[0];
    let found = targets(page, &metrics);

    // A notehead sits on a staff line, and the stem it carries starts at its
    // edge and is thinner than it is. Picking by how small a box is would
    // answer the stem here; picking by what the mark is answers the note.
    let head = middle(bounds(first_mark(&layout, MarkRole::Notehead), &metrics));
    let hit = at(&found, head).expect("a click on a notehead lands on something");
    assert_eq!(hit.role, MarkRole::Notehead);
    assert_eq!(
        hit.source,
        Source::new(chord_at(&score, 0, 0, 0, 0).notes[0].id)
    );

    // Away from any of it, the staff itself is what is under the point.
    let staff = &page.systems[0].staves[0];
    let empty = Point::new(page.systems[0].right - 1.5, staff.top + 2.0);
    let hit = at(&found, empty).expect("a click on a staff line lands on the staff");
    assert_eq!(hit.role, MarkRole::StaffLine);
    assert_eq!(hit.source, Source::new(staff_of(&score, 0, 0).id));

    // Off the music entirely.
    assert!(at(&found, Point::new(-10.0, -10.0)).is_none());
    assert!(at(&[], head).is_none());
}

#[test]
fn only_what_names_something_can_be_picked() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);

    let mut score = grand_staff_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    for page in &layout.pages {
        let named = Layout::page_marks(page)
            .filter(|mark| mark.source.is_some())
            .count();
        let drawn = Layout::page_marks(page).count();
        assert!(
            named < drawn,
            "this fixture is braced, so a systemic barline should be among its marks"
        );
        assert_eq!(
            targets(page, &metrics).len(),
            named,
            "every mark that names something can be picked, and nothing else"
        );
    }
}

/// What a mark says it draws has to survive being painted, or a front end
/// holding only the drawing list cannot tell one piece of ink from another.
#[test]
fn a_drawn_item_carries_what_its_mark_named() {
    let font = font_or_skip!();
    for (name, score) in identified_scores() {
        let layout = engrave(&score, &font, &NominalText, &options());
        let drawing = otofu_engrave::to_drawlist(&layout, &font);
        for (page, painted) in layout.pages.iter().zip(&drawing.pages) {
            // Painting keeps the order marks are walked in and drops only a
            // glyph the font has no codepoint for, which none of these
            // fixtures asks for.
            let wanted: Vec<Option<u64>> = Layout::page_marks(page)
                .map(|mark| mark.source.map(|source| source.id.number()))
                .collect();
            let got: Vec<Option<u64>> = painted
                .items
                .iter()
                .map(|item| item.source.map(|source| source.id))
                .collect();
            assert_eq!(wanted, got, "the painted sources in {name} differ");
        }
    }
}

/// Words, a title, a part name, a lyric and a boxed rehearsal mark that hold
/// SMuFL's characters, as other programs type them.
fn music_characters_score() -> Score {
    let direction = |kind| Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    };
    let words = |text: &str, italic, bold| {
        direction(DirectionKind::Words {
            text: text.into(),
            italic,
            bold,
            size: None,
        })
    };
    let mut measure = Measure {
        voices: vec![Voice::new(1)],
        ..Measure::new(1)
    };
    let events = &mut measure.voices[0].events;
    events.extend((0..4).map(|_| note(Step::B, 4, NoteValue::Quarter)));
    let mut mark = |event: usize, direction| match &mut events[event] {
        Event::Chord(chord) => chord.directions.push(direction),
        Event::Rest(_) => unreachable!("the bar holds notes"),
    };
    // A quarter note in a tempo and in a boxed rehearsal mark.
    mark(0, words("\u{E1D5} = 120", false, true));
    mark(
        0,
        direction(DirectionKind::Rehearsal {
            text: "A \u{E1D5}".into(),
            enclosure: Enclosure::Rectangle,
        }),
    );
    // A pedal sign and a breath mark between words, and a sharp.
    mark(1, words("con \u{E650}\u{E4CE} F\u{E262}", true, false));
    mark(2, direction(DirectionKind::Dynamic("p cresc.".into())));
    if let Event::Chord(chord) = &mut measure.voices[0].events[3] {
        chord.lyrics.push(Lyric {
            number: 1,
            text: "la\u{E1D7}".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
    }
    Score {
        info: ScoreInfo {
            title: Some("Study in \u{E260}".into()),
            ..ScoreInfo::default()
        },
        parts: vec![
            Part {
                name: Some("Horn \u{E260}".into()),
                ..part(vec![measure])
            },
            // A second part, so that the names are printed.
            Part {
                source_id: "P2".into(),
                ..part(vec![Measure {
                    voices: vec![Voice {
                        events: (0..4)
                            .map(|_| note(Step::B, 4, NoteValue::Quarter))
                            .collect(),
                        ..Voice::new(1)
                    }],
                    ..Measure::new(1)
                }])
            },
        ],
        ..Score::default()
    }
}

/// Measured with the faces that draw it, so that the music font's widths and
/// heights are what places the text and draws the box.
#[test]
fn music_characters_in_text_engrave_as_expected() {
    let font = font_or_skip!();
    let assets = otofu_font::assets_dir().expect("the font was found there");
    let mut fonts = FontLibrary::new();
    for name in ["Regular", "Bold", "It", "BoldIt"] {
        let Ok(face) = otofu_font::TextFont::load(&assets.join(format!("SourceSerif4-{name}.otf")))
        else {
            eprintln!("skipping: no text font; run scripts/fetch-assets.sh");
            return;
        };
        fonts.insert_text(face);
    }
    fonts.insert(load_font().expect("the font was loaded once already"));
    let mut score = music_characters_score();
    score.assign_ids();
    let actual = dump(&engrave(&score, &font, &fonts, &options()));
    let path = golden_path("music_characters_in_text");
    if std::env::var_os("OTOFU_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &actual).expect("failed to write the expected output");
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}\nrerun with OTOFU_UPDATE_GOLDEN=1 to create it",
            path.display()
        )
    });
    assert_eq!(normalise(&expected), normalise(&actual));
}

/// The page as a reader sees it, rasterised.
///
/// Every other golden here compares geometry, so a change that moves ink
/// without moving a number goes through: a glyph outline converted the other
/// way up, a path wound so it fills where it should have a hole, a stroke that
/// ends square instead of round. None of those move a position, and all of
/// them are visible.
///
/// The image is small on purpose. This is a regression check rather than a
/// proof, and a page three hundred pixels wide still shows where ink went. It
/// is compared byte for byte: the rasteriser is deterministic and the
/// lockfile pins it, so a difference is either a real change or a rasteriser
/// that was upgraded — and the second is a reason to look at the images
/// before regolding, not a reason to compare them loosely.
fn drawn(name: &str, score: &Score, font: &SmuflFont) {
    let layout = engrave(score, font, &NominalText, &options());
    let mut fonts = FontLibrary::new();
    fonts.insert(load_font().expect("the font was loaded once already"));
    let pages = otofu_render_svg::render(&to_drawlist(&layout, font), &fonts)
        .expect("a page the engraver made should render");
    let actual = rasterise(
        pages
            .first()
            .expect("a score engraves to at least one page"),
    );
    let path = raster_path(name);

    if std::env::var_os("OTOFU_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &actual).expect("failed to write the expected image");
        return;
    }

    let expected = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}\nrerun with OTOFU_UPDATE_GOLDEN=1 to create it",
            path.display()
        )
    });
    assert!(
        expected == actual,
        "the drawn page for {name} changed; open both images, then rerun with \
         OTOFU_UPDATE_GOLDEN=1 if the change is intended"
    );
}

/// How wide the rasterised page is drawn, in pixels.
const RASTER_WIDTH: u32 = 300;

fn rasterise(svg: &str) -> Vec<u8> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
        .expect("the backend writes SVG the rasteriser reads");
    let size = tree.size();
    let scale = RASTER_WIDTH as f32 / size.width();
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(RASTER_WIDTH, height)
        .expect("a page of that size fits in memory");
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().expect("a pixmap encodes")
}

fn raster_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"))
}

/// A title, a subtitle and a composer: a block that fills the set height on
/// its own.
fn full_heading() -> ScoreInfo {
    ScoreInfo {
        title: Some("Piano Sonata No. 14".into()),
        subtitle: Some("Op. 27 No. 2".into()),
        composer: Some("Ludwig van Beethoven".into()),
        ..ScoreInfo::default()
    }
}

/// Baseline of the heading line that says `content`.
fn heading_baseline(layout: &Layout, content: &str) -> f32 {
    layout.pages[0]
        .marks
        .iter()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == content => Some(text.position.y),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no heading says {content:?}"))
}

#[test]
fn a_full_heading_leaves_room_above_the_first_staff() {
    let font = font_or_skip!();
    let opts = options();
    let mut score = scale_score();
    score.info = full_heading();
    let layout = engrave(&score, &font, &NominalText, &opts);

    let composer = heading_baseline(&layout, "Ludwig van Beethoven");
    let staff = layout.pages[0].systems[0].staves[0].top;
    assert!(
        staff - composer >= opts.heading.gap - 0.01,
        "the first staff line is {} below the composer's baseline",
        staff - composer
    );
}

#[test]
fn a_tempo_mark_on_the_first_system_pushes_it_below_the_heading() {
    let font = font_or_skip!();
    let opts = options();
    let mut score = direction_score();
    score.info = full_heading();
    let layout = engrave(&score, &font, &NominalText, &opts);

    let composer = heading_baseline(&layout, "Ludwig van Beethoven");
    let words = layout.pages[0].systems[0]
        .marks()
        .find_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.content == "Andante" => Some(text),
            _ => None,
        })
        .expect("the tempo mark is drawn");
    let staff = layout.pages[0].systems[0].staves[0].top;
    assert!(words.position.y < staff, "premise: the mark stands above");
    let ink_top = words.position.y - words.size;
    assert!(
        ink_top - composer >= opts.heading.clearance - 0.01,
        "the tempo mark's top is {} below the composer's baseline",
        ink_top - composer
    );
}

/// Three scores between them cover what the geometry goldens cannot see:
/// glyph outlines, filled paths, and stroked lines of several thicknesses.
#[test]
fn a_grand_staff_draws_as_expected() {
    let font = font_or_skip!();
    drawn("grand_staff", &grand_staff_score(), &font);
}

#[test]
fn slurs_draw_as_expected() {
    let font = font_or_skip!();
    drawn("slurs", &slur_score(), &font);
}

#[test]
fn graces_draw_as_expected() {
    let font = font_or_skip!();
    drawn("grace_notes", &grace_score(), &font);
}

/// The score breaks, at these settings, into three systems of bars 1-9,
/// 10-19 and 20-24. The full first system is tall enough to stand alone on
/// its page; the shorter second and third, once the empty part leaves them,
/// share the next one.
#[test]
fn hide_empty_staves_always_hides_an_empty_part_after_the_first_system() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.hide_empty = HideEmptyStaves::Always;
    // Pinned open: this test is about which staves a system shows, and a
    // closed-up page would put both systems on one page.
    no_packing(&mut opts);
    let score = hide_empty_score(None);
    check_with("hide_empty_staves_always", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    let system1 = &layout.pages[0].systems[0];
    let system2 = &layout.pages[1].systems[0];
    assert_eq!(
        system1.staves.len(),
        6,
        "the first system always shows every staff"
    );
    assert_eq!(
        system2.staves.len(),
        5,
        "the second system leaves out the part that plays nothing in it"
    );

    let span = |system: &SystemLayout| system.staves.last().unwrap().top - system.staves[0].top;
    assert!(
        span(system2) < span(system1),
        "a system holding fewer staves has a shorter span: {} vs {}",
        span(system2),
        span(system1)
    );
}

/// The same score, but the empty part's bars 1-16 are marked hidden by the
/// source: it hides in the first two systems, where the mark and the
/// emptiness agree, and shows in the third, which the mark never reached.
#[test]
fn hide_empty_staves_as_source_honours_the_marked_range() {
    let font = font_or_skip!();
    let mut opts = options();
    // Pinned to factor 1: the fixture's system split (see
    // `hide_empty_score`) is calibrated against natural-width breaking.
    opts.system.least_stretch = 1.0;
    assert_eq!(
        opts.system.hide_empty,
        HideEmptyStaves::AsSource,
        "premise: the default is what this golden exercises"
    );
    let score = hide_empty_score(Some(16));
    check_with("hide_empty_staves_source", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    // Both hidden systems are shorter than the full one, so here — unlike the
    // `Always` golden — a page holds two of them.
    let system1 = &layout.pages[0].systems[0];
    let system2 = &layout.pages[0].systems[1];
    let system3 = &layout.pages[1].systems[0];
    assert_eq!(
        system1.staves.len(),
        5,
        "the source's mark is honoured in the first system too"
    );
    assert_eq!(
        system2.staves.len(),
        5,
        "the mark still covers every bar of the second system"
    );
    assert_eq!(
        system3.staves.len(),
        6,
        "the mark stops at bar 16, so the third system shows the part again"
    );
}

/// A bracketed family of three parts and a braced family of two: hiding
/// leaves each with one visible member, where a bracket over one remaining
/// staff is dropped and a brace is kept.
#[test]
fn hide_empty_staves_groups_drops_a_bracket_left_with_one_staff() {
    let font = font_or_skip!();
    let mut opts = options();
    opts.system.hide_empty = HideEmptyStaves::Always;
    let score = hide_empty_groups_score();
    check_with("hide_empty_staves_groups", &score, &font, &opts);

    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert!(
        systems.len() >= 2,
        "premise: the score breaks into more than one system"
    );
    let system2 = systems[1];
    assert_eq!(
        system2.staves.len(),
        2,
        "the second system leaves out both families' rests-after-bar-1 members"
    );

    let bracket_group = Source::new(score.groups[0].id);
    let brace_group = Source::new(score.groups[1].id);
    let has_mark = |system: &SystemLayout, role: MarkRole, source: Source| {
        system
            .marks()
            .any(|mark| mark.role() == role && mark.source == Some(source))
    };
    assert!(
        !has_mark(system2, MarkRole::Bracket, bracket_group),
        "a bracket left with one visible staff, once it covered more in the \
         whole score, draws nothing a barline alone does not"
    );
    assert!(
        has_mark(system2, MarkRole::Brace, brace_group),
        "a brace over one visible staff still says the family belongs together"
    );
}

/// `PartNames::WhenSeveral` asks the whole score, not what a system leaves
/// visible: a system that hides every part but the piano still names it,
/// because the score as a whole has two parts.
#[test]
fn a_lone_visible_part_still_gets_its_name_from_the_whole_score() {
    let font = font_or_skip!();
    let opts = options();
    assert_eq!(
        opts.system.hide_empty,
        HideEmptyStaves::AsSource,
        "premise: the voice hides on the strength of its own source mark"
    );
    let score = hidden_voice_and_piano_score(24);
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert!(
        systems.len() >= 2,
        "premise: the score breaks into more than one system"
    );
    assert_eq!(
        systems[0].staves.len(),
        2,
        "premise: the voice hides even in the first system"
    );

    let piano = score.parts[1].id;
    let text_marks = |system: &SystemLayout, role: MarkRole| -> Vec<(Source, String)> {
        system
            .marks()
            .filter_map(|mark| match (&mark.kind, mark.source) {
                (MarkKind::Text(text), Some(source)) if text.role == role => {
                    Some((source, text.content.clone()))
                }
                _ => None,
            })
            .collect()
    };
    assert!(
        text_marks(systems[0], MarkRole::PartName)
            .contains(&(Source::nth(piano, Part::NAME), "Piano".to_owned())),
        "the piano is the only staff system 1 shows, but the score still has two parts"
    );

    let later = systems.last().unwrap();
    let abbreviations = text_marks(later, MarkRole::PartName);
    if !abbreviations.is_empty() {
        assert!(
            abbreviations.contains(&(Source::nth(piano, Part::ABBREVIATION), "Pno.".to_owned())),
            "a later system abbreviates the piano's name the same way"
        );
    }
}

/// Three single-staff parts, one bar per system (see
/// `one_measure_per_system_options`): "Hidden" plays bars 1 and 3 but rests,
/// source-hidden, through bar 2; "Line" carries an octave line from bar 1 to
/// bar 3 and always plays; "Always" always plays too, so the middle system
/// still holds two staves once "Hidden" leaves it — a wrong remap would land
/// the line on "Always" rather than silently finding no staff at all.
fn octave_line_below_a_hidden_part_score() -> Score {
    let mut hidden1 = Measure::new(1);
    hidden1.attributes.clef = Some(Clef::TREBLE);
    hidden1.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Whole));
    hidden1.voices.push(voice);

    let mut hidden2 = Measure::new(2);
    hidden2.hidden_in_source = true;
    let mut voice = Voice::new(1);
    voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
    hidden2.voices.push(voice);

    let mut hidden3 = Measure::new(3);
    hidden3.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::B, 4, NoteValue::Whole));
    hidden3.voices.push(voice);

    let playing = |number: u32, first: bool, step: Step| {
        let mut measure = Measure::new(number);
        if first {
            measure.attributes.clef = Some(Clef::TREBLE);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        }
        if number == 3 {
            measure.right_barline = Barline::Final;
        }
        let mut voice = Voice::new(1);
        voice.events.push(note(step, 4, NoteValue::Whole));
        measure.voices.push(voice);
        measure
    };
    let line_bars: Vec<Measure> = (1..=3).map(|n| playing(n, n == 1, Step::G)).collect();
    let always_bars: Vec<Measure> = (1..=3).map(|n| playing(n, n == 1, Step::E)).collect();

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![
            Part {
                source_id: "P1".into(),
                name: Some("Hidden".into()),
                staves: vec![Staff::new(vec![hidden1, hidden2, hidden3])],
                ..Part::default()
            },
            Part {
                source_id: "P2".into(),
                name: Some("Line".into()),
                staves: vec![Staff::new(line_bars)],
                ..Part::default()
            },
            Part {
                source_id: "P3".into(),
                name: Some("Always".into()),
                staves: vec![Staff::new(always_bars)],
                ..Part::default()
            },
        ],
        ..Score::default()
    };
    score.assign_ids();

    let chord_id = |score: &Score, measure: usize| match &score.parts[1].staves[0].measures[measure]
        .voices[0]
        .events[0]
    {
        Event::Chord(chord) => chord.id,
        Event::Rest(_) => panic!("expected a chord at part 2 measure {measure}"),
    };
    let spanner = Spanner::new(
        SpannerKind::OctaveLine { octaves: 1 },
        chord_id(&score, 0),
        chord_id(&score, 2),
    );
    score.parts[1].spanners.push(spanner);
    score.assign_ids();
    score
}

/// The remap `Shown::build` applies to a spanner's `staff_index` when a
/// staff above it hides is exercised here: the octave line's own part is not
/// the one that hides, but its position in the unfiltered `staves` list
/// shifts once the part above it is left out of the middle system.
#[test]
fn an_octave_line_stays_on_its_own_staff_once_a_staff_above_it_hides() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = octave_line_below_a_hidden_part_score();
    let layout = engrave(
        &score,
        &font,
        &NominalText,
        &one_measure_per_system_options(),
    );
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert_eq!(systems.len(), 3, "premise: one system per bar");

    let middle = systems[1];
    assert_eq!(
        middle.staves.len(),
        2,
        "premise: \"Hidden\" leaves the middle system, \"Line\" and \"Always\" stay"
    );

    let spanner = score.parts[1].spanners[0].id;
    let line_marks: Vec<&Mark> = middle
        .marks()
        .filter(|mark| {
            mark.source == Some(Source::new(spanner)) && mark.role() == MarkRole::OctaveLine
        })
        .collect();
    assert!(
        !line_marks.is_empty(),
        "the pass-through segment should be drawn on the middle system"
    );

    let line_staff_top = middle.staves[0].top;
    let always_staff_top = middle.staves[1].top;
    for mark in &line_marks {
        let y = {
            let b = bounds(mark, &metrics);
            0.5 * (b.top + b.bottom)
        };
        assert!(
            (y - line_staff_top).abs() < (y - always_staff_top).abs(),
            "the line stands nearer its own staff (top {line_staff_top}) than the other \
             visible one (top {always_staff_top}); a broken remap would land it on the wrong \
             staff instead of failing loudly"
        );
    }
}

/// A voice of three quarter-note chords in a 4/4 measure: a visible chord,
/// then `middle`, then another visible chord. Nothing else in the bar
/// competes for room, so any change in spacing around `middle` is its own.
fn three_event_score(middle: Event) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events.push(note(Step::C, 4, NoteValue::Quarter));
    voice.events.push(middle);
    voice.events.push(note(Step::E, 4, NoteValue::Quarter));
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// The sole staff's sole measure's columns, so two layouts can be compared
/// column for column.
fn columns_of(layout: &Layout) -> Vec<Column> {
    layout.pages[0].systems[0].staves[0].measures[0]
        .columns
        .clone()
}

/// A single-note chord on the middle line, hidden or not, with an optional
/// accidental to probe whether a hidden chord's own ink leaks into the
/// spacing around it.
fn probe_chord(visible: bool, spaced_when_hidden: bool, accidental: Option<Accidental>) -> Chord {
    let mut chord = Chord::single(Pitch::new(Step::B, 0, 3), Duration::new(NoteValue::Quarter));
    chord.notes[0].visible = visible;
    chord.notes[0].accidental = accidental;
    chord.spaced_when_hidden = spaced_when_hidden;
    chord
}

/// A hidden chord that keeps a column (`spaced_when_hidden`) still gets one,
/// as many as an otherwise identical bar where it is drawn — but the column
/// asks for none of its own ink, so a wide accidental on it does not push its
/// neighbours apart.
#[test]
fn a_hidden_spaced_chord_keeps_its_column_but_adds_no_ink_floor() {
    let font = font_or_skip!();

    let plain_hidden = engrave(
        &three_event_score(Event::Chord(probe_chord(false, true, None))),
        &font,
        &NominalText,
        &options(),
    );
    let sharp_hidden = engrave(
        &three_event_score(Event::Chord(probe_chord(
            false,
            true,
            Some(Accidental::Sharp),
        ))),
        &font,
        &NominalText,
        &options(),
    );
    let plain_visible = engrave(
        &three_event_score(Event::Chord(probe_chord(true, true, None))),
        &font,
        &NominalText,
        &options(),
    );

    assert_eq!(
        columns_of(&plain_hidden).len(),
        columns_of(&plain_visible).len(),
        "a hidden chord that keeps a column must not drop it from the bar"
    );
    assert_eq!(
        columns_of(&plain_hidden),
        columns_of(&sharp_hidden),
        "a hidden chord's accidental must leave its column at the curve's own width, not widen it"
    );
}

/// A hidden chord that keeps no column (`!spaced_when_hidden`) spaces
/// exactly like an invisible rest in its place: the two are indistinguishable
/// to everything but the marks they would draw.
#[test]
fn an_unspaced_hidden_chord_spaces_like_an_invisible_rest() {
    let font = font_or_skip!();

    let hidden = engrave(
        &three_event_score(Event::Chord(probe_chord(false, false, None))),
        &font,
        &NominalText,
        &options(),
    );
    let rest = engrave(
        &three_event_score(Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter)))),
        &font,
        &NominalText,
        &options(),
    );

    assert_eq!(
        columns_of(&hidden),
        columns_of(&rest),
        "a hidden chord that keeps no column must space exactly like an invisible rest there"
    );
}

/// A rest hidden by hand keeps a column at the start of a bar, as a hidden
/// chord does, so the note after it does not slide to the barline; nothing is
/// drawn there.
#[test]
fn a_spaced_hidden_rest_keeps_its_column_and_draws_nothing() {
    let font = font_or_skip!();
    let engraved = |first: Event| {
        let mut score = three_event_score(note(Step::D, 4, NoteValue::Quarter));
        score.parts[0].staves[0].measures[0].voices[0].events[0] = first;
        engrave(&score, &font, &NominalText, &options())
    };
    let mut rest = Rest::spacer(Duration::new(NoteValue::Quarter));
    rest.spaced_when_hidden = true;

    let spaced = engraved(Event::Rest(rest));
    let chord = engraved(Event::Chord(probe_chord(false, true, None)));
    let gap = engraved(Event::Rest(Rest::spacer(Duration::new(NoteValue::Quarter))));

    assert_eq!(columns_of(&spaced), columns_of(&chord));
    // The second note's column, which is the first one where a gap has none.
    assert!(columns_of(&spaced)[1].x > columns_of(&gap)[0].x);
    let marks = &spaced.pages[0].systems[0].staves[0].measures[0].marks;
    assert!(marks.iter().all(|mark| mark.role() != MarkRole::Rest));
}

/// A single hidden chord, high enough to need ledger lines, with a dot, an
/// accidental and an articulation — everything `emit_chord` draws through
/// `marks` rather than `curves` — sitting in an otherwise plain bar.
fn hidden_chord_with_ink_score() -> Score {
    let mut chord = Chord::single(
        Pitch::new(Step::C, 0, 6),
        Duration::dotted(NoteValue::Quarter, 1),
    );
    chord.notes[0].visible = false;
    chord.notes[0].accidental = Some(Accidental::Sharp);
    chord.articulations.push(Articulation::Staccato);
    let mut score = three_event_score(Event::Chord(chord));
    score.assign_ids();
    score
}

/// A hidden chord draws none of the ink `emit_chord` would otherwise put on
/// the page: no notehead, dot, accidental, articulation or ledger line — it
/// is excluded entirely from the layout's marks.
#[test]
fn a_hidden_chord_draws_no_marks_of_its_own() {
    let font = font_or_skip!();
    let score = hidden_chord_with_ink_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let chord = chord_at(&score, 0, 0, 0, 1);
    let ids: Vec<Id> = layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .filter_map(|mark| mark.source)
        .map(|source| source.id)
        .collect();
    assert!(
        !ids.contains(&chord.id) && !ids.contains(&chord.notes[0].id),
        "no mark should carry the hidden chord's or its note's id"
    );
}

/// A voice made only of hidden chords puts nothing on the page, so the voice
/// beside it is engraved as the staff's only one: its high notes keep their
/// stems down rather than being turned up as an upper voice's would be.
#[test]
fn a_voice_of_hidden_chords_leaves_the_visible_voice_its_own_stems() {
    let font = font_or_skip!();
    let score_with = |hidden_voice: bool| {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.right_barline = Barline::Final;
        let mut upper = Voice::new(1);
        for step in [Step::A, Step::B, Step::C, Step::D] {
            let octave = if step == Step::A || step == Step::B {
                5
            } else {
                6
            };
            upper.events.push(note(step, octave, NoteValue::Quarter));
        }
        measure.voices.push(upper);
        if hidden_voice {
            let mut chord =
                Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Whole));
            chord.notes[0].visible = false;
            let mut lower = Voice::new(2);
            lower.events.push(Event::Chord(chord));
            measure.voices.push(lower);
        }
        Score {
            parts: vec![part(vec![measure])],
            ..Score::default()
        }
    };
    let stems = |score: &Score| -> Vec<(f32, f32, f32, f32)> {
        let layout = engrave(score, &font, &NominalText, &options());
        layout
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .filter_map(|mark| match &mark.kind {
                MarkKind::Line(line) if line.role == MarkRole::Stem => {
                    Some((line.from.x, line.from.y, line.to.x, line.to.y))
                }
                _ => None,
            })
            .collect()
    };

    let alone = stems(&score_with(false));
    assert!(
        alone.iter().all(|(_, from, _, to)| to > from),
        "premise: notes this high take stems down on their own, got {alone:?}"
    );
    assert_eq!(stems(&score_with(true)), alone);
}

/// A trill line stopping on a hidden chord is still drawn, and ends exactly
/// where it would have had the chord been printed: the position is read from
/// the layout the same way whether or not the chord itself draws anything.
#[test]
fn a_trill_line_still_stops_on_a_hidden_chord_at_its_own_position() {
    let font = font_or_skip!();
    let visible_score = trill_lines_score();
    let mut hidden_score = trill_lines_score();
    let Event::Chord(d5) = &mut hidden_score.parts[0].staves[0].measures[1].voices[0].events[1]
    else {
        unreachable!("bar 2's second event is the D5 the line stops on");
    };
    d5.notes[0].visible = false;

    let bar2_spanner = visible_score.parts[0].spanners[1].id;
    assert_eq!(
        bar2_spanner, hidden_score.parts[0].spanners[1].id,
        "premise: both scores are built the same way and assign the same ids"
    );

    let visible_layout = engrave(&visible_score, &font, &NominalText, &options());
    let hidden_layout = engrave(&hidden_score, &font, &NominalText, &options());

    let kinds_of = |layout: &Layout| -> Vec<MarkKind> {
        trill_marks(layout, bar2_spanner)
            .into_iter()
            .map(|mark| mark.kind.clone())
            .collect()
    };
    let visible_marks = kinds_of(&visible_layout);
    let hidden_marks = kinds_of(&hidden_layout);
    assert!(
        !visible_marks.is_empty(),
        "premise: the line draws something"
    );
    assert_eq!(
        visible_marks, hidden_marks,
        "the trill line must stop at the same position whether or not the chord it stops on is drawn"
    );

    let d5 = chord_at(&hidden_score, 0, 1, 0, 1);
    let has_own_marks = hidden_layout
        .pages
        .iter()
        .flat_map(Layout::page_marks)
        .any(|mark| mark.source == Some(Source::new(d5.notes[0].id)));
    assert!(
        !has_own_marks,
        "the hidden chord itself must still draw no marks"
    );
}

/// Four eighth chords beamed together by explicit `Begin`/`Continue`/
/// `Continue`/`End` markers, so grouping does not depend on the metre; the
/// third is hidden.
fn beamed_run_with_a_hidden_member_score(hide_third: bool) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for (index, step) in [Step::C, Step::D, Step::E, Step::F].into_iter().enumerate() {
        let mut chord = Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Eighth));
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            1 | 2 => BeamAction::Continue,
            _ => BeamAction::End,
        }];
        if hide_third && index == 2 {
            chord.notes[0].visible = false;
        }
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A beamed run with one hidden member draws only the beam segment that does
/// not reach it: the run before the hidden chord still beams (two notes are
/// enough), and the note after it, alone, keeps its flag instead.
#[test]
fn a_beamed_run_with_a_hidden_member_draws_no_segment_reaching_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = beamed_run_with_a_hidden_member_score(true);
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let beams: Vec<&Mark> = staff.measures[0]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Beam)
        .collect();
    assert_eq!(
        beams.len(),
        1,
        "only the run before the hidden chord is long enough to beam"
    );
    let beam_right = bounds(beams[0], &metrics).right;
    let hidden_x = staff.measures[0].columns[2].x;
    assert!(
        beam_right < hidden_x,
        "the beam (right edge {beam_right}) must not reach the hidden chord's column ({hidden_x})"
    );
}

/// Text metrics that hold one family, `Narrow`, whose letters are half the
/// width of everything else's.
struct PerFamily;

impl TextMetrics for PerFamily {
    fn width(&self, text: &str, italic: bool, bold: bool) -> f32 {
        self.width_in(None, text, italic, bold)
    }

    fn descent(&self) -> f32 {
        0.3
    }

    fn has_family(&self, family: &str) -> bool {
        family == "Narrow"
    }

    fn width_in(&self, family: Option<&str>, text: &str, _italic: bool, _bold: bool) -> f32 {
        let advance = match family {
            Some("Narrow") => 0.25,
            _ => 0.5,
        };
        text.chars().count() as f32 * advance
    }

    fn descent_in(&self, _family: Option<&str>) -> f32 {
        0.3
    }
}

fn narrow_lyrics(family: Option<&str>) -> EngraveOptions {
    let mut opts = options();
    opts.part_names.show = otofu_engrave::PartNames::Always;
    opts.lyrics.family = family.map(str::to_owned);
    opts
}

/// A sung score with a title and a named part, so there is text to leave alone.
fn titled_song_score() -> Score {
    let mut score = song_score();
    score.info.title = Some("A Song".into());
    score.parts[0].name = Some("Voice".into());
    score
}

fn text_marks_of(layout: &Layout) -> Vec<&otofu_engrave::layout::TextMark> {
    layout
        .pages
        .iter()
        .flat_map(|page| {
            page.marks
                .iter()
                .chain(page.systems.iter().flat_map(|system| system.marks()))
        })
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) => Some(text),
            _ => None,
        })
        .collect()
}

#[test]
fn a_lyric_family_the_metrics_hold_marks_and_measures_the_lyrics() {
    let font = font_or_skip!();
    let opts = narrow_lyrics(Some("Narrow"));
    let layout = engrave(&titled_song_score(), &font, &PerFamily, &opts);
    let metrics = Metrics::new(&font, &PerFamily);

    let texts = text_marks_of(&layout);
    assert!(
        texts.iter().any(|text| text.role == MarkRole::Heading)
            && texts.iter().any(|text| text.role == MarkRole::PartName),
        "premise: the score has a title and a part name"
    );
    let mut lyrics = 0;
    for text in &texts {
        if text.role == MarkRole::Lyric {
            lyrics += 1;
            assert_eq!(text.family.as_deref(), Some("Narrow"), "{}", text.content);
        } else {
            assert_eq!(text.family, None, "{:?} {}", text.role, text.content);
        }
    }
    assert!(lyrics > 0, "premise: the score is sung");

    let syllable = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .find(|mark| {
            matches!(&mark.kind, MarkKind::Text(text)
                if text.role == MarkRole::Lyric && text.content == "words")
        })
        .expect("the fixture sings 'words'");
    let rect = bounds(syllable, &metrics);
    let expected = 0.25 * "words".chars().count() as f32 * opts.lyrics.size;
    assert!(
        (rect.right - rect.left - expected).abs() < 1e-4,
        "the ink should be {expected} wide, got {}",
        rect.right - rect.left
    );

    // Placed by the same narrow width it is measured by: a centred syllable
    // placed by the stack's wider width would sit left of its notehead.
    let centre = 0.5 * (rect.left + rect.right);
    let nearest_head = layout
        .pages
        .iter()
        .flat_map(|page| page.systems.iter())
        .flat_map(|system| system.marks())
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => {
                Some(glyph.position.x + 0.5 * metrics.width(glyph.glyph))
            }
            _ => None,
        })
        .min_by(|a, b| (a - centre).abs().total_cmp(&(b - centre).abs()))
        .expect("the fixture has noteheads");
    assert!(
        (nearest_head - centre).abs() < 1e-3,
        "the syllable is centred at {centre}, its notehead at {nearest_head}"
    );
}

#[test]
fn a_lyric_family_the_metrics_lack_changes_nothing() {
    let font = font_or_skip!();
    let score = titled_song_score();
    let with_absent = engrave(&score, &font, &PerFamily, &narrow_lyrics(Some("Absent")));
    let without = engrave(&score, &font, &PerFamily, &narrow_lyrics(None));
    assert_eq!(with_absent, without);
}

/// A bar of eighth notes under syllables much wider than the notes' own room.
fn long_syllables_score() -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.key = Some(Key::C_MAJOR);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    measure.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for step in [
        Step::C,
        Step::D,
        Step::E,
        Step::F,
        Step::G,
        Step::A,
        Step::B,
        Step::C,
    ] {
        let mut chord = Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Eighth));
        chord.lyrics.push(Lyric {
            number: 1,
            text: "Constantinople".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        });
        voice.events.push(Event::Chord(chord));
    }
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn a_narrower_lyric_family_narrows_lyric_bound_measures() {
    let font = font_or_skip!();
    let score = long_syllables_score();
    let floor = |family: Option<&str>| -> f32 {
        otofu_engrave::spacing_report(&score, &font, &PerFamily, &narrow_lyrics(family))
            .systems
            .iter()
            .flat_map(|system| system.measures_detail.iter())
            .flat_map(|measure| measure.steps.iter())
            .map(|step| step.floor_excess)
            .sum()
    };
    let plain = floor(None);
    let narrow = floor(Some("Narrow"));
    assert!(plain > 0.0, "premise: the syllables set the floor");
    assert!(
        narrow < plain,
        "narrow lyrics should need less room, {narrow} against {plain}"
    );
}

/// Rests with a source position. Bar 1: quarter rests at B4 (the middle line,
/// its anchor), at A5 and unplaced, then a note. Bar 2: a whole-measure rest at
/// D5 (the fourth line, its anchor). Bar 3: two voices, the second opening with
/// a quarter rest at D4 that the voice shift must not move.
fn rest_positions_score() -> Score {
    let placed = |duration: Duration, position: Option<(Step, i8)>| {
        Event::Rest(Rest {
            position,
            ..Rest::new(duration)
        })
    };
    let quarter = Duration::new(NoteValue::Quarter);

    let mut first = Measure::new(1);
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::C_MAJOR);
    first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(placed(quarter, Some((Step::B, 4))));
    voice.events.push(placed(quarter, Some((Step::A, 5))));
    voice.events.push(placed(quarter, None));
    voice.events.push(note(Step::C, 5, NoteValue::Quarter));
    first.voices.push(voice);

    let mut second = Measure::new(2);
    let mut voice = Voice::new(1);
    voice
        .events
        .push(placed(Duration::Measure, Some((Step::D, 5))));
    second.voices.push(voice);

    let mut third = Measure::new(3);
    third.right_barline = Barline::Final;
    let mut upper = Voice::new(1);
    for _ in 0..4 {
        upper.events.push(note(Step::G, 5, NoteValue::Quarter));
    }
    let mut lower = Voice::new(2);
    lower.events.push(placed(quarter, Some((Step::D, 4))));
    lower.events.push(placed(quarter, None));
    lower
        .events
        .push(placed(Duration::new(NoteValue::Half), None));
    third.voices.push(upper);
    third.voices.push(lower);

    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    }
}

/// Where the rest at (measure, voice, event) of a one-staff score stands: the
/// y of its glyph below the staff's top line.
fn rest_depth(
    score: &mut Score,
    font: &SmuflFont,
    measure: usize,
    voice: usize,
    event: usize,
) -> f32 {
    score.assign_ids();
    let layout = engrave(score, font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let id = rest_at(score, 0, measure, voice, event).id;
    match &mark_of(staff, MarkRole::Rest, id).kind {
        MarkKind::Glyph(glyph) => glyph.position.y - staff.top,
        _ => panic!("a rest is a glyph"),
    }
}

#[test]
fn rest_positions_engrave_as_expected() {
    let font = font_or_skip!();
    check("rest_positions", &rest_positions_score(), &font);
}

/// One staff with a rest of `duration`, standing where `position` says, and a
/// note after it so that a lone quarter rest does not stand for the bar.
fn lone_rest_score(clef: Clef, duration: Duration, position: Option<(Step, i8)>) -> Score {
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(clef);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice.events.push(Event::Rest(Rest {
        position,
        ..Rest::new(duration)
    }));
    if duration != Duration::Measure {
        voice.events.push(note(Step::C, 4, NoteValue::Half));
        voice.events.push(note(Step::C, 4, NoteValue::Quarter));
    }
    measure.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

/// A position that is the rest's own anchor is the position it has without
/// one, so a source that states it changes nothing.
#[test]
fn a_rest_at_its_anchor_draws_where_an_unplaced_one_does() {
    let font = font_or_skip!();
    let quarter = Duration::new(NoteValue::Quarter);
    for (clef, duration, position) in [
        (Clef::TREBLE, quarter, (Step::B, 4)),
        (Clef::TREBLE, Duration::Measure, (Step::D, 5)),
        (Clef::BASS, quarter, (Step::D, 3)),
    ] {
        let unplaced = rest_depth(&mut lone_rest_score(clef, duration, None), &font, 0, 0, 0);
        let placed = rest_depth(
            &mut lone_rest_score(clef, duration, Some(position)),
            &font,
            0,
            0,
            0,
        );
        assert_eq!(placed, unplaced, "{duration:?} at {position:?} on {clef:?}");
    }
}

/// Each step the source puts a rest above the middle line lifts it half a
/// staff space; A5 is six steps above B4.
#[test]
fn a_placed_rest_moves_by_its_steps() {
    let font = font_or_skip!();
    let mut score = rest_positions_score();
    let unplaced = rest_depth(&mut score, &font, 0, 0, 2);
    let placed = rest_depth(&mut score, &font, 0, 0, 1);
    assert!(
        (unplaced - placed - 3.0).abs() < 1e-3,
        "the A5 rest stands {} above the unplaced one",
        unplaced - placed
    );
}

/// The position already says where the rest stands among the voices, so the
/// shift that keeps an unplaced second-voice rest off the first voice's does
/// not apply.
#[test]
fn a_placed_rest_in_a_second_voice_takes_no_voice_shift() {
    let font = font_or_skip!();
    let mut score = rest_positions_score();
    let placed = rest_depth(&mut score, &font, 2, 1, 0);
    // D4 is one step below the bottom line, which is 4 spaces down.
    assert!((placed - 4.5).abs() < 1e-3, "the rest stands {placed} down");
    let unplaced = rest_depth(&mut score, &font, 2, 1, 1);
    assert!(
        (unplaced - 3.0).abs() < 1e-3,
        "premise: an unplaced second-voice rest is shifted {unplaced} down"
    );
}

/// Two voices rest together: the second states its position, the first may
/// not. The voice shift alone would put the first rest one space from the
/// second, and two eighth rests that close read as one sixteenth rest.
///
/// The first rest is an eighth and the second `second_value`; two of one value
/// are drawn once, so a test of the voices' own places needs them to differ.
fn paired_rests_score(
    first: Option<(Step, i8)>,
    second: Option<(Step, i8)>,
    second_value: NoteValue,
) -> Score {
    let rest = |position, value| {
        Event::Rest(Rest {
            position,
            ..Rest::new(Duration::new(value))
        })
    };
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(3, 8));
    let mut upper = Voice::new(1);
    upper.events.push(note(Step::A, 5, NoteValue::Quarter));
    upper.events.push(rest(first, NoteValue::Eighth));
    let mut lower = Voice::new(2);
    lower.events.push(note(Step::A, 3, NoteValue::Quarter));
    lower.events.push(rest(second, second_value));
    measure.voices = vec![upper, lower];
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn an_unplaced_rest_clears_a_placed_rest_of_another_voice() {
    let font = font_or_skip!();
    let sixteenth = NoteValue::Sixteenth;
    // B4 is the middle line, where the unplaced rest's shift alone would put
    // it one space away.
    let mut score = paired_rests_score(None, Some((Step::B, 4)), sixteenth);
    let upper = rest_depth(&mut score, &font, 0, 0, 1);
    let lower = rest_depth(&mut score, &font, 0, 1, 1);
    assert!((lower - 2.0).abs() < 1e-3, "the placed rest is at {lower}");
    assert!(
        (lower - upper - 2.0).abs() < 1e-3,
        "the rests stand {} apart",
        lower - upper
    );

    // Neither placed: each keeps its own voice's shift, as before.
    let mut score = paired_rests_score(None, None, sixteenth);
    let upper = rest_depth(&mut score, &font, 0, 0, 1);
    let lower = rest_depth(&mut score, &font, 0, 1, 1);
    assert!((upper - 1.0).abs() < 1e-3, "the upper rest is at {upper}");
    assert!((lower - 3.0).abs() < 1e-3, "the lower rest is at {lower}");

    // Both placed: the source decides, even a step apart.
    let mut score = paired_rests_score(Some((Step::B, 4)), Some((Step::A, 4)), sixteenth);
    let upper = rest_depth(&mut score, &font, 0, 0, 1);
    let lower = rest_depth(&mut score, &font, 0, 1, 1);
    assert!((lower - upper - 0.5).abs() < 1e-3, "{upper}, {lower}");
}

/// A rest's dots follow the rest when the voice shift moves it, so they stay in
/// the space beside it as for a rest on the middle line.
#[test]
fn a_voice_shifted_rest_takes_its_dots_along() {
    let font = font_or_skip!();
    let dotted_rest = |value| Event::Rest(Rest::new(Duration::dotted(value, 1)));
    let dotted_note = |step, octave, value| {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, octave),
            Duration::dotted(value, 1),
        ))
    };
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(3, 4));
    let mut upper = Voice::new(1);
    upper.events.push(dotted_rest(NoteValue::Quarter));
    upper
        .events
        .push(dotted_note(Step::A, 5, NoteValue::Quarter));
    let mut lower = Voice::new(2);
    lower.events.push(dotted_rest(NoteValue::Eighth));
    lower
        .events
        .push(dotted_note(Step::C, 4, NoteValue::Quarter));
    lower
        .events
        .push(dotted_note(Step::E, 4, NoteValue::Eighth));
    measure.voices = vec![upper, lower];
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };

    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let glyph_y = |role, id| match &mark_of(staff, role, id).kind {
        MarkKind::Glyph(glyph) => glyph.position.y - staff.top,
        _ => panic!("a {role:?} is a glyph"),
    };
    let upper_rest = rest_at(&score, 0, 0, 0, 0).id;
    let lower_rest = rest_at(&score, 0, 0, 1, 0).id;
    // The middle line is 2 spaces down and the dot of a rest standing on it
    // is half a space above; the voices move the rests one space up and down.
    assert!((glyph_y(MarkRole::Rest, upper_rest) - 1.0).abs() < 1e-3);
    assert!((glyph_y(MarkRole::Rest, lower_rest) - 3.0).abs() < 1e-3);
    let upper_dot = glyph_y(MarkRole::AugmentationDot, upper_rest);
    let lower_dot = glyph_y(MarkRole::AugmentationDot, lower_rest);
    assert!(
        (upper_dot - 0.5).abs() < 1e-3,
        "the upper dot is at {upper_dot}"
    );
    assert!(
        (lower_dot - 2.5).abs() < 1e-3,
        "the lower dot is at {lower_dot}"
    );
}

/// How many rest marks each voice's rest at event 1 of the first measure has.
fn rest_mark_counts(score: &mut Score, font: &SmuflFont) -> [usize; 2] {
    score.assign_ids();
    let layout = engrave(score, font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    [0, 1].map(|voice| marks_of(staff, MarkRole::Rest, rest_at(score, 0, 0, voice, 1).id).len())
}

#[test]
fn two_voices_resting_together_draw_one_rest() {
    let font = font_or_skip!();

    // Neither placed: one rest on the middle line rather than one per voice
    // shift. It belongs to the first voice's rest.
    let mut score = paired_rests_score(None, None, NoteValue::Eighth);
    assert_eq!(rest_mark_counts(&mut score, &font), [1, 0]);
    let depth = rest_depth(&mut score, &font, 0, 0, 1);
    assert!((depth - 2.0).abs() < 1e-3, "the rest is at {depth}");

    // Either one placed: the source's position wins, whichever voice has it.
    for (first, second) in [(None, Some((Step::A, 4))), (Some((Step::A, 4)), None)] {
        let mut score = paired_rests_score(first, second, NoteValue::Eighth);
        assert_eq!(rest_mark_counts(&mut score, &font), [1, 0]);
        let depth = rest_depth(&mut score, &font, 0, 0, 1);
        assert!((depth - 2.5).abs() < 1e-3, "the rest is at {depth}");
    }

    // Different values: each voice keeps its rest.
    let mut score = paired_rests_score(None, None, NoteValue::Sixteenth);
    assert_eq!(rest_mark_counts(&mut score, &font), [1, 1]);
}

/// A quarter or half chord on one pitch with the marks given.
fn marked_note(step: Step, octave: i8, value: NoteValue, marks: Vec<Articulation>) -> Chord {
    let mut chord = Chord::single(Pitch::new(step, 0, octave), Duration::new(value));
    chord.articulations = marks;
    chord
}

/// Bar one: a bowed note with its stem up, one with its stem down, a bowed
/// note with a finger number, and a rest. Bar two: two voices, each with a
/// bowed half note twice.
fn bowing_score() -> Score {
    let quarter = NoteValue::Quarter;
    let mut fingered = marked_note(Step::G, 4, quarter, vec![Articulation::DownBow]);
    fingered.notes[0].fingering = Some(Fingering {
        text: "2".into(),
        placement: None,
    });
    let first = treble_measure(
        TimeSignature::new(4, 4),
        vec![
            Event::Chord(marked_note(
                Step::E,
                4,
                quarter,
                vec![Articulation::DownBow],
            )),
            Event::Chord(marked_note(Step::C, 5, quarter, vec![Articulation::UpBow])),
            Event::Chord(fingered),
            Event::Rest(Rest::new(Duration::new(quarter))),
        ],
    );
    let voice = |id: u8, step: Step, octave: i8, mark: Articulation| {
        let mut voice = Voice::new(id);
        voice.events = (0..2)
            .map(|_| Event::Chord(marked_note(step, octave, NoteValue::Half, vec![mark])))
            .collect();
        voice
    };
    let mut second = Measure::new(2);
    second.right_barline = Barline::Final;
    second.voices = vec![
        voice(2, Step::C, 5, Articulation::UpBow),
        voice(3, Step::E, 4, Articulation::DownBow),
    ];
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second])],
        ..Score::default()
    }
}

#[test]
fn bowing_engraves_as_expected() {
    let font = font_or_skip!();
    check("bowing", &bowing_score(), &font);
}

/// The bowing glyphs drawn for one chord, wherever on `staff` they were drawn.
fn bowing_marks(staff: &StaffLayout, id: Id) -> Vec<&Mark> {
    staff
        .measures
        .iter()
        .flat_map(|measure| measure.marks.iter())
        .filter(|mark| {
            mark.role() == MarkRole::Articulation
                && mark.source.is_some_and(|source| source.id == id)
                && glyph_name(mark).starts_with("strings")
        })
        .collect()
}

#[test]
fn a_bowing_mark_stands_above_the_staff() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = bowing_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // The first note's stem goes up and the second's down, so the mark clears
    // the staff edge in one case and a stem tip in the other.
    for (event, glyph) in [(0, "stringsDownBow"), (1, "stringsUpBow")] {
        let marks = bowing_marks(staff, chord_at(&score, 0, 0, 0, event).id);
        assert_eq!(marks.len(), 1);
        assert_eq!(glyph_name(marks[0]), glyph);
        let ink = bounds(marks[0], &metrics);
        assert!(
            ink.bottom < staff.top,
            "the bowing mark's ink bottom {} is not above the top line {}",
            ink.bottom,
            staff.top
        );
    }
}

#[test]
fn a_bowing_mark_stands_outside_a_fingering() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = bowing_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let chord = chord_at(&score, 0, 0, 0, 2);
    let finger = marks_of(staff, MarkRole::Fingering, chord.notes[0].id);
    let marks = bowing_marks(staff, chord.id);
    assert_eq!((finger.len(), marks.len()), (1, 1));
    let (finger_top, _) = glyph_ink(&metrics, finger[0]);
    let bow = bounds(marks[0], &metrics);
    assert!(
        (bow.bottom - (finger_top - 0.5)).abs() < 1e-3,
        "the bowing mark's ink bottom {} is not half a space over the fingering {finger_top}",
        bow.bottom
    );
}

#[test]
fn a_bowing_mark_in_a_lower_voice_goes_below() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = bowing_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let bottom_line = staff.top + 4.0;
    for event in 0..2 {
        let upper = bowing_marks(staff, chord_at(&score, 0, 1, 0, event).id);
        let lower = bowing_marks(staff, chord_at(&score, 0, 1, 1, event).id);
        assert_eq!((upper.len(), lower.len()), (1, 1));
        assert!(bounds(upper[0], &metrics).bottom < staff.top);
        let ink = bounds(lower[0], &metrics);
        assert!(
            ink.top > bottom_line,
            "the lower voice's bowing mark starts at {}, not under the staff {bottom_line}",
            ink.top
        );
    }
}

#[test]
fn every_bowing_glyph_is_in_the_font() {
    let font = font_or_skip!();
    for mark in [Articulation::UpBow, Articulation::DownBow] {
        for above in [true, false] {
            let name = mark.glyph_name(above);
            assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
        }
    }
}

/// The marks of a player and the newer marks of the notehead, the bowings
/// aside.
const PLAYING_MARKS: [Articulation; 14] = [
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

/// Those of [`PLAYING_MARKS`] that stand outside the staff.
fn outside_playing_marks() -> impl Iterator<Item = Articulation> {
    PLAYING_MARKS
        .into_iter()
        .filter(|mark| mark.stands_outside_staff())
}

/// Every mark on a note with its stem up and one with its stem down, then the
/// cases where marks meet other things: a finger number with a bow, a trill and
/// a fermata, a chord, a tie over a barline, a slur, two voices, two marks at
/// one notehead and a tuplet.
fn playing_marks_score() -> Score {
    use Articulation as A;
    let quarter = NoteValue::Quarter;
    let q = |step: Step, octave: i8, marks: Vec<Articulation>| {
        Event::Chord(marked_note(step, octave, quarter, marks))
    };
    let pairs: Vec<Event> = PLAYING_MARKS
        .into_iter()
        .flat_map(|mark| [q(Step::F, 4, vec![mark]), q(Step::E, 5, vec![mark])])
        .collect();
    let mut measures: Vec<Measure> = pairs
        .chunks(4)
        .map(|events| treble_measure(TimeSignature::new(4, 4), events.to_vec()))
        .collect();

    let mut busy = marked_note(Step::G, 4, quarter, vec![A::Harmonic, A::UpBow]);
    busy.notes[0].fingering = Some(Fingering {
        text: "2".into(),
        placement: None,
    });
    busy.ornament = Some(Ornament::new(OrnamentKind::Trill));
    busy.fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    let mut chord = marked_note(Step::C, 5, quarter, vec![A::Stopped]);
    chord.notes.push(Note::new(Pitch::new(Step::G, 0, 5)));
    measures.push(treble_measure(
        TimeSignature::new(4, 4),
        vec![
            Event::Chord(busy),
            Event::Chord(chord),
            Event::Rest(Rest::new(Duration::new(quarter))),
            q(Step::A, 4, vec![A::SnapPizzicato]),
        ],
    ));
    measures.push(treble_measure(
        TimeSignature::new(4, 4),
        vec![
            q(Step::A, 4, Vec::new()),
            q(Step::E, 5, vec![A::Open]),
            q(Step::G, 5, vec![A::Harmonic]),
            q(Step::E, 5, vec![A::TripleTongue]),
        ],
    ));

    let voice = |id: u8, step: Step, octave: i8| {
        let mut voice = Voice::new(id);
        voice.events = [A::SnapPizzicato, A::DoubleTongue]
            .into_iter()
            .map(|mark| {
                let marks = vec![A::Harmonic, mark];
                Event::Chord(marked_note(step, octave, NoteValue::Half, marks))
            })
            .collect();
        voice
    };
    let mut two_voices = Measure::new(1);
    two_voices.voices = vec![voice(1, Step::C, 5), voice(2, Step::E, 4)];
    measures.push(two_voices);

    let triplet: Vec<Event> = [A::Stopped, A::HalfStopped, A::Fingernails]
        .into_iter()
        .enumerate()
        .map(|(index, mark)| {
            let mut chord = Chord::single(
                Pitch::new(Step::C, 0, 5),
                Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2)),
            );
            chord.articulations = vec![mark];
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            chord.tuplet_style.placement = Some(Placement::Above);
            chord.tuplet_style.bracket = otofu_model::TupletBracket::Shown;
            Event::Chord(chord)
        })
        .collect();
    let mut last = vec![
        q(Step::F, 4, vec![A::Spiccato, A::SoftAccent]),
        q(Step::E, 5, vec![A::Spiccato, A::Tenuto]),
    ];
    last.extend(triplet);
    last.push(q(Step::G, 4, Vec::new()));
    measures.push(treble_measure(TimeSignature::new(4, 4), last));

    for (number, measure) in measures.iter_mut().enumerate() {
        measure.number = number as u32 + 1;
        measure.right_barline = Barline::Regular;
    }
    if let Some(measure) = measures.last_mut() {
        measure.right_barline = Barline::Final;
    }
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    };
    // The snap pizzicato tied over the barline, then a slur over a harmonic.
    span(&mut score, SpannerKind::Tie, (0, 7, 0, 3), (0, 8, 0, 0));
    span(&mut score, SpannerKind::Slur, (0, 8, 0, 1), (0, 8, 0, 3));
    score
}

/// One 4/4 bar in the treble clef holding `events`.
fn playing_bar(events: Vec<Event>) -> Score {
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(TimeSignature::new(4, 4), events)])],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// The mark drawn for entry `index` of a chord's list, which is what a click on
/// it names.
fn articulation_mark(staff: &StaffLayout, chord: Id, index: usize) -> &Mark {
    let source = Source::attached(chord, Attached::Articulation, index);
    let found: Vec<&Mark> = staff
        .measures
        .iter()
        .flat_map(|measure| &measure.marks)
        .filter(|mark| mark.source == Some(source))
        .collect();
    assert_eq!(found.len(), 1, "entry {index} of chord {}", chord.number());
    found[0]
}

#[test]
fn every_playing_mark_glyph_is_in_the_font() {
    let font = font_or_skip!();
    for mark in PLAYING_MARKS {
        for above in [true, false] {
            let name = mark.glyph_name(above);
            assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
        }
    }
}

#[test]
fn playing_marks_engrave_as_expected() {
    let font = font_or_skip!();
    check("playing_marks", &playing_marks_score(), &font);
}

#[test]
fn playing_marks_of_the_head_stand_in_the_spaces() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // Each of the two stands where the older mark of its kind would.
    for (mark, like) in [
        (Articulation::Spiccato, Articulation::Staccatissimo),
        (Articulation::SoftAccent, Articulation::Accent),
    ] {
        for (step, octave) in [(Step::F, 4), (Step::A, 4), (Step::E, 5), (Step::D, 5)] {
            let drawn = |mark: Articulation| {
                let score = playing_bar(vec![Event::Chord(marked_note(
                    step,
                    octave,
                    NoteValue::Quarter,
                    vec![mark],
                ))]);
                let layout = engrave(&score, &font, &NominalText, &options());
                let staff = &layout.pages[0].systems[0].staves[0];
                let chord = chord_at(&score, 0, 0, 0, 0);
                let ink = bounds(articulation_mark(staff, chord.id, 0), &metrics);
                let head = marks_of(staff, MarkRole::Notehead, chord.notes[0].id);
                let MarkKind::Glyph(drawn) = &articulation_mark(staff, chord.id, 0).kind else {
                    panic!("expected a glyph mark");
                };
                (drawn.position.y, ink, bounds(head[0], &metrics))
            };
            let (y, ink, head) = drawn(mark);
            assert_eq!(y, drawn(like).0, "{mark:?} on {step:?}{octave}");
            // Away from the stem: below a note under the middle line.
            if octave == 4 {
                assert!(ink.top > head.bottom, "{mark:?} on {step:?}{octave}");
            } else {
                assert!(ink.bottom < head.top, "{mark:?} on {step:?}{octave}");
            }
        }
    }
}

#[test]
fn playing_marks_outside_clear_the_staff_and_a_fingering() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for mark in outside_playing_marks() {
        // Stem up, stem down, and each again with a finger number.
        let events = [
            (Step::F, 4, false),
            (Step::E, 5, false),
            (Step::F, 4, true),
            (Step::E, 5, true),
        ]
        .map(|(step, octave, fingered)| {
            let mut chord = marked_note(step, octave, NoteValue::Quarter, vec![mark]);
            if fingered {
                chord.notes[0].fingering = Some(Fingering {
                    text: "2".into(),
                    placement: None,
                });
            }
            Event::Chord(chord)
        });
        let score = playing_bar(events.to_vec());
        let layout = engrave(&score, &font, &NominalText, &options());
        let page = &layout.pages[0];
        let staff = &page.systems[0].staves[0];
        let picks = targets(page, &metrics);
        for event in 0..4 {
            let chord = chord_at(&score, 0, 0, 0, event);
            let ink = bounds(articulation_mark(staff, chord.id, 0), &metrics);
            assert!(ink.bottom < staff.top, "{mark:?} on event {event}");
            // A click on it picks the mark itself.
            let centre = Point::new((ink.left + ink.right) * 0.5, (ink.top + ink.bottom) * 0.5);
            let picked = at(&picks, centre).map(|target| target.source);
            assert_eq!(
                picked,
                Some(Source::attached(chord.id, Attached::Articulation, 0)),
                "{mark:?} on event {event}"
            );
            if event >= 2 {
                let finger = marks_of(staff, MarkRole::Fingering, chord.notes[0].id);
                let (finger_top, _) = glyph_ink(&metrics, finger[0]);
                assert!(
                    (ink.bottom - (finger_top - 0.5)).abs() < 1e-3,
                    "{mark:?} starts {} over the number",
                    finger_top - ink.bottom
                );
            }
        }
    }
}

#[test]
fn playing_marks_in_a_lower_voice_go_below() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for mark in outside_playing_marks() {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        measure.voices = [(1, Step::C, 5), (2, Step::E, 4)]
            .map(|(id, step, octave)| {
                let mut voice = Voice::new(id);
                let marks = vec![mark, Articulation::UpBow];
                voice.events = vec![Event::Chord(marked_note(
                    step,
                    octave,
                    NoteValue::Whole,
                    marks,
                ))];
                voice
            })
            .into();
        let mut score = Score {
            info: ScoreInfo::default(),
            parts: vec![part(vec![measure])],
            ..Score::default()
        };
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];

        for (voice, above) in [(0, true), (1, false)] {
            let chord = chord_at(&score, 0, 0, voice, 0);
            let drawn = articulation_mark(staff, chord.id, 0);
            assert_eq!(glyph_name(drawn), mark.glyph_name(above));
            let inner = bounds(drawn, &metrics);
            let outer = bounds(articulation_mark(staff, chord.id, 1), &metrics);
            // The first of the list stands nearest the note on either side.
            if above {
                assert!(inner.bottom < staff.top, "{mark:?}");
                assert!(outer.bottom < inner.top, "{mark:?}");
            } else {
                assert!(inner.top > staff.top + 4.0, "{mark:?}");
                assert!(outer.top > inner.bottom, "{mark:?}");
            }
        }
    }
}

#[test]
fn playing_marks_stand_under_a_trill_and_a_fermata() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for mark in outside_playing_marks() {
        let mut chord = marked_note(
            Step::G,
            4,
            NoteValue::Quarter,
            vec![mark, Articulation::UpBow],
        );
        chord.notes[0].fingering = Some(Fingering {
            text: "2".into(),
            placement: None,
        });
        chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
        chord.fermata = Some(Fermata {
            shape: FermataShape::Normal,
            placement: None,
        });
        let score = playing_bar(vec![Event::Chord(chord)]);
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let chord = chord_at(&score, 0, 0, 0, 0);
        let ink = |mark: &Mark| bounds(mark, &metrics);
        let outwards = [
            ink(marks_of(staff, MarkRole::Fingering, chord.notes[0].id)[0]),
            ink(articulation_mark(staff, chord.id, 0)),
            ink(articulation_mark(staff, chord.id, 1)),
            ink(marks_of(staff, MarkRole::Ornament, chord.id)[0]),
            ink(marks_of(staff, MarkRole::Fermata, chord.id)[0]),
        ];
        for pair in outwards.windows(2) {
            assert!(pair[1].bottom < pair[0].top, "{mark:?}: {pair:?}");
        }
    }
}

#[test]
fn playing_marks_stay_under_a_slur() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // Slurred from the first note to the last, over stems down (the slur
    // starts at the heads) and stems up (at the stems' tips).
    let slurred = |octave: i8, marks: &[Articulation]| {
        let events = [Step::E, Step::F, Step::G, Step::E]
            .map(|step| {
                Event::Chord(marked_note(
                    step,
                    octave,
                    NoteValue::Quarter,
                    marks.to_vec(),
                ))
            })
            .to_vec();
        let mut score = playing_bar(events);
        span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 3));
        for event in &mut score.parts[0].staves[0].measures[0].voices[0].events {
            let Event::Chord(chord) = event else {
                unreachable!()
            };
            chord.stem = if octave == 5 {
                StemDirection::Down
            } else {
                StemDirection::Up
            };
        }
        for spanner in &mut score.parts[0].spanners {
            spanner.placement = Some(Placement::Above);
        }
        score
    };
    for octave in [4, 5] {
        for mark in outside_playing_marks() {
            let score = slurred(octave, &[mark]);
            let layout = engrave(&score, &font, &NominalText, &options());
            let staff = &layout.pages[0].systems[0].staves[0];
            let points = slur_points(staff);
            assert!(!points.is_empty());
            for event in 0..4 {
                let chord = chord_at(&score, 0, 0, 0, event);
                let ink = bounds(articulation_mark(staff, chord.id, 0), &metrics);
                for point in &points {
                    assert!(
                        !(ink.left..=ink.right).contains(&point.x) || point.y < ink.top,
                        "{mark:?} at octave {octave}, event {event}: {point:?} in {ink:?}"
                    );
                }
            }
        }
    }

    // A bowing stands outside the slur, whose end stays at the notehead.
    let ends = |marks: &[Articulation]| {
        let layout = engrave(&slurred(5, marks), &font, &NominalText, &options());
        let points = slur_points(&layout.pages[0].systems[0].staves[0]);
        (points.first().copied(), points.last().copied())
    };
    assert_eq!(ends(&[Articulation::UpBow]), ends(&[]));
}

#[test]
fn playing_marks_leave_room_after_a_spiccato() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for next in [
        Articulation::SoftAccent,
        Articulation::Accent,
        Articulation::Tenuto,
    ] {
        for (step, octave) in [(Step::F, 4), (Step::G, 4), (Step::E, 5), (Step::D, 5)] {
            let score = playing_bar(vec![Event::Chord(marked_note(
                step,
                octave,
                NoteValue::Quarter,
                vec![Articulation::Spiccato, next],
            ))]);
            let layout = engrave(&score, &font, &NominalText, &options());
            let staff = &layout.pages[0].systems[0].staves[0];
            let chord = chord_at(&score, 0, 0, 0, 0);
            let stroke = bounds(articulation_mark(staff, chord.id, 0), &metrics);
            let other = bounds(articulation_mark(staff, chord.id, 1), &metrics);
            assert!(
                !touching(stroke, other),
                "{next:?} on {step:?}{octave}: {stroke:?} and {other:?}"
            );
        }
    }
}

#[test]
fn playing_marks_are_passed_by_a_tuplet() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for mark in outside_playing_marks() {
        // A bracket on the side of the stems, with a trill over one mark and a
        // bowing on the neighbour.
        let mut score = tuplet_score();
        let voice = &mut score.parts[0].staves[0].measures[0].voices[0];
        for (index, event) in voice.events.iter_mut().enumerate() {
            let Event::Chord(chord) = event else {
                unreachable!()
            };
            chord.articulations = vec![if index % 3 == 2 {
                Articulation::UpBow
            } else {
                mark
            }];
            chord.stem = StemDirection::Up;
            chord.tuplet_style.placement = Some(Placement::Above);
            chord.tuplet_style.bracket = otofu_model::TupletBracket::Shown;
            if index == 1 {
                chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
            }
        }
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let tuplets = inked(&layout, &metrics, MarkRole::Tuplet);
        let mut signs = inked(&layout, &metrics, MarkRole::Articulation);
        signs.extend(inked(&layout, &metrics, MarkRole::Ornament));
        assert_eq!((signs.len(), tuplets.is_empty()), (7, false));
        for (_, tuplet) in &tuplets {
            for (_, sign) in &signs {
                assert!(
                    !touching(*tuplet, *sign),
                    "{mark:?}: {tuplet:?} and {sign:?}"
                );
            }
        }
    }
}

/// Two bars of quarter notes holding two overlapping line brackets: number 1
/// above the staff, turned down at both ends, from the first note to the
/// third of bar two; number 2 below it, turned up where it opens and plain
/// where it closes, from the third note to the first of bar two.
fn line_brackets_score() -> Score {
    let bracket = |kind: DirectionKind, placement: Placement| Direction {
        kind,
        placement: Some(placement),
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let notes = |steps: [(Step, i8); 4], marks: [Option<Direction>; 4]| -> Vec<Event> {
        steps
            .into_iter()
            .zip(marks)
            .map(|((step, octave), mark)| {
                let mut chord = Chord::single(
                    Pitch::new(step, 0, octave),
                    Duration::new(NoteValue::Quarter),
                );
                chord.directions.extend(mark);
                Event::Chord(chord)
            })
            .collect()
    };
    let first = treble_measure(
        TimeSignature::new(4, 4),
        notes(
            [(Step::C, 4), (Step::D, 4), (Step::E, 4), (Step::F, 4)],
            [
                Some(bracket(
                    DirectionKind::BracketStart {
                        number: 1,
                        end: LineEnd::Down,
                        dashed: false,
                    },
                    Placement::Above,
                )),
                None,
                Some(bracket(
                    DirectionKind::BracketStart {
                        number: 2,
                        end: LineEnd::Up,
                        dashed: false,
                    },
                    Placement::Below,
                )),
                None,
            ],
        ),
    );
    let mut second = Measure::new(2);
    second.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice.events = notes(
        [(Step::G, 4), (Step::A, 4), (Step::B, 4), (Step::C, 5)],
        [
            Some(bracket(
                DirectionKind::BracketStop {
                    number: 2,
                    end: LineEnd::None,
                },
                Placement::Below,
            )),
            None,
            Some(bracket(
                DirectionKind::BracketStop {
                    number: 1,
                    end: LineEnd::Down,
                },
                Placement::Above,
            )),
            None,
        ],
    );
    second.voices.push(voice);
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second])],
        ..Score::default()
    }
}

#[test]
fn line_brackets_engrave_as_expected() {
    let font = font_or_skip!();
    check("line_brackets", &line_brackets_score(), &font);
}

/// The lines one bracket draws on a system as `(from, to)`, the bracket named
/// by its start direction: first its own line, then its turned ends.
fn bracket_lines(system: &SystemLayout, start: Source) -> Vec<(Point, Point)> {
    system
        .marks()
        .filter(|mark| mark.role() == MarkRole::Direction && mark.source == Some(start))
        .map(|mark| match &mark.kind {
            MarkKind::Line(line) => (line.from, line.to),
            _ => panic!("a bracket is drawn in lines"),
        })
        .collect()
}

/// The start directions of the two brackets of [`line_brackets_score`].
fn bracket_starts(score: &Score) -> (Source, Source) {
    (
        Source::attached(chord_at(score, 0, 0, 0, 0).id, Attached::Direction, 0),
        Source::attached(chord_at(score, 0, 0, 0, 2).id, Attached::Direction, 0),
    )
}

/// The length of a turned end, which is Finale's.
const BRACKET_HOOK: f32 = 1.0;

#[test]
fn a_line_bracket_turns_its_hooks_as_written() {
    let font = font_or_skip!();
    let mut score = line_brackets_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let (above, below) = bracket_starts(&score);

    // Turned down at both ends: the line, then one hook at each end.
    let lines = bracket_lines(system, above);
    assert_eq!(lines.len(), 3);
    let (line_from, line_to) = lines[0];
    assert!((line_from.y - line_to.y).abs() < 1e-3);
    for (hook, x) in lines[1..].iter().zip([line_from.x, line_to.x]) {
        assert!((hook.0.x - x).abs() < 1e-3 && (hook.1.x - x).abs() < 1e-3);
        assert!(
            (hook.1.y - hook.0.y - BRACKET_HOOK).abs() < 1e-3,
            "the hook runs {} down the page",
            hook.1.y - hook.0.y
        );
    }

    // Turned up where it opens, and drawn plain where it closes.
    let lines = bracket_lines(system, below);
    assert_eq!(lines.len(), 2, "the plain end has no hook");
    let (line_from, _) = lines[0];
    assert!((lines[1].0.x - line_from.x).abs() < 1e-3);
    assert!(
        (lines[1].0.y - lines[1].1.y - BRACKET_HOOK).abs() < 1e-3,
        "the hook runs up the page"
    );
}

#[test]
fn a_line_bracket_runs_from_its_start_to_its_stop() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = line_brackets_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let staff = &system.staves[0];
    let head = metrics.width("noteheadBlack");

    let ends = |from: (usize, usize), to: (usize, usize)| {
        (
            notehead_position(staff, chord_at(&score, 0, from.0, 0, from.1).notes[0].id).x,
            notehead_position(staff, chord_at(&score, 0, to.0, 0, to.1).notes[0].id).x + head,
        )
    };
    let (above, below) = bracket_starts(&score);
    for (source, (left, right)) in [(above, ends((0, 0), (1, 2))), (below, ends((0, 2), (1, 0)))] {
        let (from, to) = bracket_lines(system, source)[0];
        assert!(
            (from.x - left).abs() < 1e-3 && (to.x - right).abs() < 1e-3,
            "the line runs {}..{}, not from the start head {left} to the stop head's right edge {right}",
            from.x,
            to.x
        );
    }

    // A bracket above the staff stands over it, and one below stands under it.
    assert!(bracket_lines(system, above)[0].0.y < staff.top);
    assert!(bracket_lines(system, below)[0].0.y > staff.top + 4.0);
}

/// Sets the heights the source gave the two ends of the bracket above the
/// staff in [`line_brackets_score`], bar one's first note and bar two's third.
fn set_bracket_heights(score: &mut Score, start: Option<i32>, stop: Option<i32>) {
    for (measure, event, height) in [(0, 0, start), (1, 2, stop)] {
        let Event::Chord(chord) =
            &mut score.parts[0].staves[0].measures[measure].voices[0].events[event]
        else {
            panic!("expected a chord");
        };
        chord.directions[0].source_height = height;
    }
}

#[test]
fn a_line_bracket_with_source_heights_slopes_between_them() {
    let font = font_or_skip!();
    let mut score = line_brackets_score();
    set_bracket_heights(&mut score, Some(20), Some(35));
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let system = &layout.pages[0].systems[0];
    let top = system.staves[0].top;
    let (above, _) = bracket_starts(&score);

    // Tenths above the top line, one end at 2.0 staff spaces and the other at
    // 3.5, each hook turning down from its own end.
    let lines = bracket_lines(system, above);
    assert_eq!(lines.len(), 3);
    let (from, to) = lines[0];
    assert!((from.y - (top - 2.0)).abs() < 1e-3, "starts at {}", from.y);
    assert!((to.y - (top - 3.5)).abs() < 1e-3, "stops at {}", to.y);
    for (hook, end) in lines[1..].iter().zip([from, to]) {
        assert!((hook.0.x - end.x).abs() < 1e-3 && (hook.0.y - end.y).abs() < 1e-3);
        assert!((hook.1.y - end.y - BRACKET_HOOK).abs() < 1e-3);
    }
}

#[test]
fn a_line_bracket_with_one_source_height_stays_on_its_row() {
    let font = font_or_skip!();
    let mut level = line_brackets_score();
    level.assign_ids();
    let level_layout = engrave(&level, &font, &NominalText, &options());
    let (above, _) = bracket_starts(&level);
    let level_lines = bracket_lines(&level_layout.pages[0].systems[0], above);

    // A slope needs both ends; a lone height says nothing about the other.
    for (start, stop) in [(Some(20), None), (None, Some(35))] {
        let mut score = line_brackets_score();
        set_bracket_heights(&mut score, start, stop);
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let lines = bracket_lines(&layout.pages[0].systems[0], above);
        let (from, to) = lines[0];
        assert!((from.y - to.y).abs() < 1e-3, "the line slopes");
        assert!((from.y - level_lines[0].0.y).abs() < 1e-3);
    }
}

#[test]
fn a_line_bracket_across_a_system_break_hooks_only_its_true_ends() {
    let font = font_or_skip!();
    let mut score = line_brackets_score();
    score.assign_ids();
    let layout = engrave(
        &score,
        &font,
        &NominalText,
        &one_measure_per_system_options(),
    );
    let systems: Vec<&SystemLayout> = layout.pages.iter().flat_map(|page| &page.systems).collect();
    assert_eq!(systems.len(), 2, "one bar per system");
    let (above, _) = bracket_starts(&score);

    // The first system holds the start and its hook, and the line runs on to
    // the system's edge with nothing turned there.
    let lines = bracket_lines(systems[0], above);
    assert_eq!(lines.len(), 2);
    assert!(
        (lines[1].0.x - lines[0].0.x).abs() < 1e-3,
        "the hook is at the start"
    );
    assert!(
        lines[0].1.x > lines[1].0.x,
        "the line runs on past its start"
    );

    // The second system picks the line up at its left, with no hook there,
    // and turns the stop's end.
    let lines = bracket_lines(systems[1], above);
    assert_eq!(lines.len(), 2);
    assert!(
        (lines[1].0.x - lines[0].1.x).abs() < 1e-3,
        "the only hook is at the stop"
    );
    assert!(
        lines[0].0.x > systems[1].left,
        "the line opens inside the system"
    );
}

/// Three one-staff parts over two systems (a break before bar 2), so that the
/// names draw on the first and the abbreviations on the second: a name whose
/// display carries a flat, one that is split over two lines, and a plain one.
fn part_name_display_score() -> Score {
    let part = |id: &str, name: &str, abbreviation: &str| {
        let bar = |number: u32| {
            let mut measure = Measure::new(number);
            if number == 1 {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.key = Some(Key::C_MAJOR);
                measure.attributes.time = Some(TimeSignature::new(2, 4));
            }
            let mut voice = Voice::new(1);
            voice.events.push(note(Step::G, 4, NoteValue::Half));
            measure.voices.push(voice);
            measure
        };
        let mut second = bar(2);
        second.system_break = Some(Break::System);
        Part {
            source_id: id.into(),
            name: Some(name.into()),
            abbreviation: Some(abbreviation.into()),
            staves: vec![Staff::new(vec![bar(1), second])],
            ..Part::default()
        }
    };
    let mut clarinet = part("P1", "Clarinet in Bb", "Cl.");
    clarinet.name_display = Some("Clarinet in B\u{266d}".into());
    let mut pair = part("P2", "1 2", "1 2");
    pair.name_display = Some("1\n2".into());
    pair.abbreviation_display = Some("1\n2".into());
    let mut score = Score {
        parts: vec![clarinet, pair, part("P3", "Flute", "Fl.")],
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn part_name_display_options() -> EngraveOptions {
    let mut opts = options();
    opts.system.breaks = SystemBreaks::Written;
    // A test that keeps one part would otherwise draw no name at all.
    opts.part_names.show = PartNames::Always;
    opts
}

/// The marks that make up one part's name on a system, in drawing order, as
/// text content or glyph name with the position.
fn name_marks(system: &SystemLayout, part: &Part, which: u16) -> Vec<(String, Point)> {
    system
        .marks()
        .filter(|mark| mark.source == Some(Source::nth(part.id, which)))
        .filter_map(|mark| match &mark.kind {
            MarkKind::Text(text) if text.role == MarkRole::PartName => {
                Some((text.content.clone(), text.position))
            }
            MarkKind::Glyph(glyph) if glyph.role == MarkRole::PartName => {
                Some((glyph.glyph.to_owned(), glyph.position))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn part_name_displays_engrave_as_expected() {
    let font = font_or_skip!();
    check_with(
        "part_name_display",
        &part_name_display_score(),
        &font,
        &part_name_display_options(),
    );
}

#[test]
fn a_two_line_part_name_draws_two_centred_lines() {
    let font = font_or_skip!();
    let opts = part_name_display_options();
    let score = part_name_display_score();
    let layout = engrave(&score, &font, &NominalText, &opts);
    let systems = &layout.pages[0].systems;
    assert_eq!(
        systems.len(),
        2,
        "premise: a name system and an abbreviation system"
    );
    let size = opts.part_names.size;

    for (system, which) in [(&systems[0], Part::NAME), (&systems[1], Part::ABBREVIATION)] {
        let lines = name_marks(system, &score.parts[1], which);
        assert_eq!(
            lines
                .iter()
                .map(|(content, _)| content.as_str())
                .collect::<Vec<_>>(),
            ["1", "2"]
        );
        // Finale's step between the lines of a name, in sizes.
        let step = lines[1].1.y - lines[0].1.y;
        assert!((step - 1.146 * size).abs() < 1e-3, "step {step}");
        assert_eq!(lines[0].1.x, lines[1].1.x, "both lines end at one edge");

        // The middle of the two lines' capitals is the middle of the staff.
        let staff = &system.staves[1];
        let middle = 0.5 * (lines[0].1.y + lines[1].1.y) - 0.5 * size;
        let staff_middle = staff.top + 2.0;
        assert!(
            (middle - staff_middle).abs() < 1e-3,
            "centred on {middle}, the staff on {staff_middle}"
        );
    }
}

#[test]
fn a_flat_in_a_part_name_draws_as_a_glyph() {
    let font = font_or_skip!();
    let opts = part_name_display_options();
    let score = part_name_display_score();
    let layout = engrave(&score, &font, &NominalText, &opts);
    let name = name_marks(&layout.pages[0].systems[0], &score.parts[0], Part::NAME);
    assert_eq!(
        name.iter()
            .map(|(content, _)| content.as_str())
            .collect::<Vec<_>>(),
        ["Clarinet in B", "csymAccidentalFlat"]
    );
    // The glyph starts where the text ends, on the same baseline.
    let advance = NominalText.width("Clarinet in B", false, false) * opts.part_names.size;
    assert!((name[1].1.x - (name[0].1.x + advance)).abs() < 1e-3);
    assert_eq!(name[0].1.y, name[1].1.y);

    // The abbreviation has no display and stays text.
    let abbreviation = name_marks(
        &layout.pages[0].systems[1],
        &score.parts[0],
        Part::ABBREVIATION,
    );
    assert_eq!(abbreviation.len(), 1);
    assert_eq!(abbreviation[0].0, "Cl.");
}

/// What the first indent is measured from is the label's widest line, so a
/// name of two lines asks no more than its longer line would alone.
#[test]
fn a_part_name_display_sets_the_indent_by_its_widest_line() {
    let font = font_or_skip!();
    let mut opts = part_name_display_options();
    opts.part_names.first_indent = 0.0;

    let indent_of = |display: &str| {
        let mut score = part_name_display_score();
        score.parts.truncate(1);
        score.parts[0].name_display = Some(display.into());
        engrave(&score, &font, &NominalText, &opts).pages[0].systems[0].left
    };
    let one_line = indent_of("Wide name");
    assert_eq!(indent_of("Wide name\nab"), one_line);
    assert_eq!(indent_of("ab\nWide name"), one_line);
    assert_eq!(indent_of("Wide name\nab\ncd"), one_line);
    assert!(indent_of("Wide") < one_line);
}

#[test]
fn every_part_name_accidental_glyph_is_in_the_font() {
    let font = font_or_skip!();
    let mut score = part_name_display_score();
    score.parts.truncate(1);
    score.parts[0].name_display = Some("\u{266d}\u{266f}\u{266e}\u{1d12a}\u{1d12b}".into());
    let layout = engrave(&score, &font, &NominalText, &part_name_display_options());
    let name = name_marks(&layout.pages[0].systems[0], &score.parts[0], Part::NAME);
    let glyphs: Vec<&str> = name.iter().map(|(glyph, _)| glyph.as_str()).collect();
    assert_eq!(
        glyphs,
        [
            "csymAccidentalFlat",
            "csymAccidentalSharp",
            "csymAccidentalNatural",
            "csymAccidentalDoubleSharp",
            "csymAccidentalDoubleFlat"
        ]
    );
    for glyph in glyphs {
        assert!(font.glyph_id(glyph).is_ok(), "{glyph} is not in the font");
    }
}

/// Three bars of four quarters: a parenthesised metronome mark with no side;
/// a dotted one with a word before it on the same beat; and one placed below.
fn metronome_score() -> Score {
    let direction = |kind: DirectionKind, placement: Option<Placement>, align| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align,
    };
    let metronome = |beat, dots, per_minute: &str, parentheses| DirectionKind::Metronome {
        beat,
        dots,
        per_minute: per_minute.into(),
        parentheses,
    };
    let bar = |number: u32, directions: Vec<Direction>| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        for beat in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
            if beat == 0 {
                chord.directions = directions.clone();
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        measure
    };
    let mut first = bar(
        1,
        vec![direction(
            metronome(NoteValue::Quarter, 0, "85", true),
            None,
            None,
        )],
    );
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::C_MAJOR);
    first.attributes.time = Some(TimeSignature::new(4, 4));
    // The mark follows the word instead of stacking over it.
    let second = bar(
        2,
        vec![
            direction(
                DirectionKind::Words {
                    text: "Allegro".into(),
                    italic: false,
                    bold: true,
                    size: None,
                },
                None,
                None,
            ),
            direction(metronome(NoteValue::Quarter, 1, "126", false), None, None),
        ],
    );
    let mut third = bar(
        3,
        vec![direction(
            metronome(NoteValue::Half, 0, "60", false),
            Some(Placement::Below),
            None,
        )],
    );
    third.right_barline = Barline::Final;
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    }
}

#[test]
fn metronome_marks_engrave_as_expected() {
    let font = font_or_skip!();
    check("metronome", &metronome_score(), &font);
}

/// The marks the direction at `index` of the chord at `measure` of the first
/// staff drew, in layout order.
fn direction_marks_from<'a>(
    staff: &'a StaffLayout,
    score: &Score,
    measure: usize,
    index: u16,
) -> Vec<&'a Mark> {
    let source = Source::attached(
        chord_at(score, 0, measure, 0, 0).id,
        Attached::Direction,
        usize::from(index),
    );
    direction_marks_of(staff)
        .into_iter()
        .filter(|mark| mark.source == Some(source))
        .collect()
}

#[test]
fn a_metronome_mark_goes_above_the_staff_by_default() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = metronome_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    for measure in [0, 1] {
        let marks = direction_marks_from(staff, &score, measure, 0);
        assert!(!marks.is_empty(), "no mark drawn in measure {measure}");
        for mark in marks {
            let ink = bounds(mark, &metrics);
            assert!(
                ink.bottom < staff.top,
                "a mark of measure {measure} ends at {}, not above the top line {}",
                ink.bottom,
                staff.top
            );
        }
    }
    // Placed below, it stands under the staff.
    for mark in direction_marks_from(staff, &score, 2, 0) {
        assert!(bounds(mark, &metrics).top > staff.top + 4.0);
    }
}

#[test]
fn a_metronome_marks_dot_follows_its_note() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = metronome_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = direction_marks_from(staff, &score, 1, 1);
    let note_mark = marks
        .iter()
        .find(|mark| matches!(&mark.kind, MarkKind::Glyph(g) if g.glyph == "metNoteQuarterUp"))
        .expect("the note was not drawn");
    let dots: Vec<_> = marks
        .iter()
        .filter(|mark| matches!(&mark.kind, MarkKind::Glyph(g) if g.glyph == "metAugmentationDot"))
        .collect();
    assert_eq!(dots.len(), 1);
    let rate = marks
        .iter()
        .find(|mark| matches!(&mark.kind, MarkKind::Text(_)))
        .expect("the rate was not drawn");
    let glyph_y = |mark: &Mark| match &mark.kind {
        MarkKind::Glyph(glyph) => glyph.position.y,
        _ => panic!("expected a glyph mark"),
    };
    let (note, dot, rate) = (
        bounds(note_mark, &metrics),
        bounds(dots[0], &metrics),
        bounds(rate, &metrics),
    );
    assert!(dot.left > note.right, "the dot is not after the note");
    assert!(
        rate.left >= dot.right - 1e-3,
        "the rate is not after the dot"
    );
    // The dot stands on the note's own baseline, level with its head.
    assert_eq!(glyph_y(dots[0]), glyph_y(note_mark));

    // The first mark has no dot.
    assert!(
        direction_marks_from(staff, &score, 0, 0).iter().all(
            |mark| !matches!(&mark.kind, MarkKind::Glyph(g) if g.glyph == "metAugmentationDot")
        )
    );
}

#[test]
fn a_metronome_mark_shares_the_row_baseline_with_words() {
    let font = font_or_skip!();
    let mut score = metronome_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let baseline = |index: u16| -> Vec<f32> {
        direction_marks_from(staff, &score, 1, index)
            .iter()
            .map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) => glyph.position.y,
                MarkKind::Text(text) => text.position.y,
                _ => panic!("unexpected mark"),
            })
            .collect()
    };
    let words = baseline(0);
    assert_eq!(words.len(), 1);
    let metronome = baseline(1);
    assert_eq!(metronome.len(), 3);
    for y in metronome {
        assert!(
            (y - words[0]).abs() < 1e-3,
            "a piece of the mark stands on {y}, not on the words' baseline {}",
            words[0]
        );
    }
}

#[test]
fn every_metronome_glyph_is_in_the_font() {
    let font = font_or_skip!();
    let beats = [
        NoteValue::Breve,
        NoteValue::Whole,
        NoteValue::Half,
        NoteValue::Quarter,
        NoteValue::Eighth,
        NoteValue::Sixteenth,
        NoteValue::ThirtySecond,
        NoteValue::SixtyFourth,
        NoteValue::HundredTwentyEighth,
        NoteValue::TwoHundredFiftySixth,
    ];
    let events = beats
        .iter()
        .map(|&beat| {
            let mut chord =
                Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
            chord.directions = vec![Direction {
                kind: DirectionKind::Metronome {
                    beat,
                    dots: 0,
                    per_minute: "60".into(),
                    parentheses: false,
                },
                placement: None,
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            }];
            Event::Chord(chord)
        })
        .collect();
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(
            TimeSignature::new(10, 4),
            events,
        )])],
        ..Score::default()
    };
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let notes: Vec<&'static str> = direction_marks_of(&layout.pages[0].systems[0].staves[0])
        .into_iter()
        .filter_map(|mark| match &mark.kind {
            MarkKind::Glyph(glyph) => Some(glyph.glyph),
            _ => None,
        })
        .collect();
    assert_eq!(notes.len(), beats.len());
    for name in notes {
        assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
    }
}

/// Three bars of four quarters: a boxed rehearsal mark, one with no box, and a
/// boxed one over a dynamic placed below on the same beat.
fn rehearsal_score() -> Score {
    let direction = |kind: DirectionKind, placement: Option<Placement>| Direction {
        kind,
        placement,
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    };
    let rehearsal = |text: &str, enclosure| DirectionKind::Rehearsal {
        text: text.into(),
        enclosure,
    };
    let bar = |number: u32, directions: Vec<Direction>| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        for beat in 0..4 {
            let mut chord =
                Chord::single(Pitch::new(Step::G, 0, 4), Duration::new(NoteValue::Quarter));
            if beat == 0 {
                chord.directions = directions.clone();
            }
            voice.events.push(Event::Chord(chord));
        }
        measure.voices.push(voice);
        measure
    };
    let mut first = bar(
        1,
        vec![direction(rehearsal("A", Enclosure::Rectangle), None)],
    );
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.key = Some(Key::C_MAJOR);
    first.attributes.time = Some(TimeSignature::new(4, 4));
    let second = bar(2, vec![direction(rehearsal("B", Enclosure::None), None)]);
    let mut third = bar(
        3,
        vec![
            direction(rehearsal("C", Enclosure::Rectangle), None),
            direction(DirectionKind::Dynamic("p".into()), Some(Placement::Below)),
        ],
    );
    third.right_barline = Barline::Final;
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third])],
        ..Score::default()
    }
}

#[test]
fn rehearsal_marks_engrave_as_expected() {
    let font = font_or_skip!();
    check("rehearsal", &rehearsal_score(), &font);
}

#[test]
fn a_rehearsal_box_encloses_its_text() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = rehearsal_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // The gap the engraver keeps between a mark's ink and its box.
    const REHEARSAL_PAD: f32 = 0.4;
    let marks = direction_marks_from(staff, &score, 0, 0);
    assert_eq!(marks.len(), 2);
    let (text, bold) = match &marks[1].kind {
        MarkKind::Text(text) => (text, text.style.bold),
        _ => panic!("the text is drawn after its box"),
    };
    assert!(bold);
    let ink = bounds(marks[1], &metrics);
    let ink_bottom = text.position.y
        + text.size
            * NominalText.ink_descent_in(None, &text.content, text.style.italic, text.style.bold);
    let MarkKind::Path(shape) = &marks[0].kind else {
        panic!("the box is drawn first");
    };
    assert!(shape.stroke.is_some());
    let frame = bounds(marks[0], &metrics);
    for (name, got, want) in [
        ("left", frame.left, ink.left - REHEARSAL_PAD),
        ("right", frame.right, ink.right + REHEARSAL_PAD),
        (
            "top",
            frame.top,
            text.position.y - text.size - REHEARSAL_PAD,
        ),
        ("bottom", frame.bottom, ink_bottom + REHEARSAL_PAD),
    ] {
        assert!(
            (got - want).abs() < 1e-3,
            "the box's {name} edge is at {got}, not at {want}"
        );
    }
}

/// The rehearsal score with its first mark circled and spelling `text`.
fn circled_rehearsal_score(text: &str) -> Score {
    let mut score = rehearsal_score();
    let Event::Chord(chord) = &mut score.parts[0].staves[0].measures[0].voices[0].events[0] else {
        unreachable!("the first event is a chord")
    };
    chord.directions[0].kind = DirectionKind::Rehearsal {
        text: text.into(),
        enclosure: Enclosure::Circle,
    };
    score
}

#[test]
fn a_circled_rehearsal_mark_is_a_circle_around_a_short_text() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = circled_rehearsal_score("A");
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = direction_marks_from(staff, &score, 0, 0);
    assert_eq!(marks.len(), 2);
    let MarkKind::Path(shape) = &marks[0].kind else {
        panic!("the circle is drawn first");
    };
    assert!(shape.stroke.is_some());
    assert!(
        shape
            .path
            .commands
            .iter()
            .all(|command| !matches!(command, PathCommand::LineTo(_))),
        "a circle has no straight side"
    );
    let frame = bounds(marks[0], &metrics);
    let ink = bounds(marks[1], &metrics);
    assert!(((frame.right - frame.left) - (frame.bottom - frame.top)).abs() < 1e-2);
    assert!(frame.left <= ink.left && frame.right >= ink.right);
    assert!(frame.top <= ink.top && frame.bottom >= ink.bottom);
}

#[test]
fn a_circled_rehearsal_mark_is_a_capsule_around_a_wide_text() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = circled_rehearsal_score("Intro");
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = direction_marks_from(staff, &score, 0, 0);
    assert_eq!(marks.len(), 2);
    let MarkKind::Path(shape) = &marks[0].kind else {
        panic!("the capsule is drawn first");
    };
    assert_eq!(
        shape
            .path
            .commands
            .iter()
            .filter(|command| matches!(command, PathCommand::LineTo(_)))
            .count(),
        2
    );
    let frame = bounds(marks[0], &metrics);
    let ink = bounds(marks[1], &metrics);
    assert!((frame.right - frame.left) > (frame.bottom - frame.top));
    assert!(frame.left <= ink.left && frame.right >= ink.right);
}

#[test]
fn an_unboxed_rehearsal_mark_draws_no_box() {
    let font = font_or_skip!();
    let mut score = rehearsal_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let marks = direction_marks_from(staff, &score, 1, 0);
    assert_eq!(marks.len(), 1);
    assert!(matches!(&marks[0].kind, MarkKind::Text(text) if text.style.bold));
}

#[test]
fn a_rehearsal_mark_goes_above_the_staff_by_default() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = rehearsal_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    for measure in 0..3 {
        let marks = direction_marks_from(staff, &score, measure, 0);
        assert!(!marks.is_empty(), "no mark drawn in measure {measure}");
        for mark in marks {
            assert!(
                bounds(mark, &metrics).bottom < staff.top,
                "a mark of measure {measure} is not above the top line"
            );
        }
    }
}

/// One bar: F sharp in parentheses, a plain B flat, a chord D4 and F4 whose
/// natural is in parentheses, and a rest.
fn accidental_parentheses_score() -> Score {
    let quarter = || Duration::new(NoteValue::Quarter);
    let mut sharp = Chord::single(Pitch::new(Step::F, 1, 4), quarter());
    sharp.notes[0].accidental = Some(Accidental::Sharp);
    sharp.notes[0].accidental_parentheses = true;
    let mut flat = Chord::single(Pitch::new(Step::B, -1, 4), quarter());
    flat.notes[0].accidental = Some(Accidental::Flat);
    let mut chord = Chord::single(Pitch::new(Step::D, 0, 4), quarter());
    let mut natural = Note::new(Pitch::new(Step::F, 0, 4));
    natural.accidental = Some(Accidental::Natural);
    natural.accidental_parentheses = true;
    chord.notes.push(natural);
    let measure = treble_measure(
        TimeSignature::new(4, 4),
        vec![
            Event::Chord(sharp),
            Event::Chord(flat),
            Event::Chord(chord),
            Event::Rest(Rest::new(quarter())),
        ],
    );
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    }
}

#[test]
fn accidental_parentheses_engrave_as_expected() {
    let font = font_or_skip!();
    check(
        "accidental_parentheses",
        &accidental_parentheses_score(),
        &font,
    );
}

/// The glyph marks of one role that belong to `id`, left to right.
fn glyphs_of(staff: &StaffLayout, role: MarkRole, id: Id) -> Vec<(&'static str, &Mark)> {
    let mut marks: Vec<_> = marks_of(staff, role, id)
        .into_iter()
        .map(|mark| (glyph_name(mark), mark))
        .collect();
    marks.sort_by(|a, b| {
        let x = |mark: &Mark| match &mark.kind {
            MarkKind::Glyph(glyph) => glyph.position.x,
            _ => unreachable!(),
        };
        x(a.1).total_cmp(&x(b.1))
    });
    marks
}

#[test]
fn parentheses_enclose_their_accidental() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = accidental_parentheses_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // The sharp, and the natural of the chord's upper note.
    for (event, note) in [(0, 0), (2, 1)] {
        let id = chord_at(&score, 0, 0, 0, event).notes[note].id;
        let accidental = glyphs_of(staff, MarkRole::Accidental, id);
        assert_eq!(accidental.len(), 3);
        assert_eq!(accidental[0].0, "accidentalParensLeft");
        assert_eq!(accidental[2].0, "accidentalParensRight");
        let ink: Vec<Rect> = accidental
            .iter()
            .map(|(_, mark)| bounds(mark, &metrics))
            .collect();
        let head = marks_of(staff, MarkRole::Notehead, id)
            .into_iter()
            .map(|mark| bounds(mark, &metrics).left)
            .fold(f32::MAX, f32::min);
        assert!(ink[0].right <= ink[1].left + 1e-3, "the left one overlaps");
        assert!(ink[1].right <= ink[2].left + 1e-3, "the right one overlaps");
        assert!(ink[2].right <= head, "the parentheses reach the head");
    }
}

#[test]
fn a_parenthesised_accidental_keeps_the_head_gap() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = accidental_parentheses_score();
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    // From the end of the accidental's last glyph to its notehead.
    let gap = |event: usize| {
        let id = chord_at(&score, 0, 0, 0, event).notes[0].id;
        let last = glyphs_of(staff, MarkRole::Accidental, id)
            .pop()
            .expect("an accidental was drawn");
        let MarkKind::Glyph(glyph) = &last.1.kind else {
            unreachable!()
        };
        let head = marks_of(staff, MarkRole::Notehead, id)
            .into_iter()
            .map(|mark| bounds(mark, &metrics).left)
            .fold(f32::MAX, f32::min);
        head - (glyph.position.x + metrics.width(last.0))
    };
    assert!(
        (gap(0) - gap(1)).abs() < 1e-3,
        "the parenthesised sharp stands {} from its head, a plain flat {}",
        gap(0),
        gap(1)
    );
}

#[test]
fn every_accidental_parenthesis_glyph_is_in_the_font() {
    let font = font_or_skip!();
    for name in ["accidentalParensLeft", "accidentalParensRight"] {
        assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
    }
}

/// A part the file declares but gives no `<part>` for has no staff in the
/// score, yet the engraver still draws one for it.
#[test]
fn a_part_with_no_staves_is_engraved_as_an_empty_staff() {
    let font = font_or_skip!();
    let mut score = scale_score();
    score.parts.push(Part {
        source_id: "P2".into(),
        ..Part::default()
    });
    score.assign_ids();
    let layout = engrave(&score, &font, &NominalText, &options());
    assert_eq!(layout.pages[0].systems[0].staves.len(), 2);
}

/// A treble staff whose low dotted half carries an "sf" below it, over a bass
/// staff whose fermata rises into the gap beside it: the gap is too small for
/// the row to clear both, so the row is centred and would land on the head.
fn squeezed_dynamic_over_a_low_note_score() -> Score {
    let mut upper = Measure::new(1);
    upper.attributes.clef = Some(Clef::TREBLE);
    upper.attributes.key = Some(Key::C_MAJOR);
    upper.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    let mut low = Chord::single(
        Pitch::new(Step::G, 1, 3),
        Duration::dotted(NoteValue::Half, 1),
    );
    low.directions = vec![Direction {
        kind: DirectionKind::Dynamic("sf".into()),
        placement: Some(Placement::Below),
        source_height: None,
        offset: Beats::from_integer(0),
        shift: 0,
        align: None,
    }];
    voice.events.push(Event::Chord(low));
    upper.voices.push(voice);

    let mut lower = Measure::new(1);
    lower.attributes.clef = Some(Clef::BASS);
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))));
    let mut high = Chord::single(
        Pitch::new(Step::G, 1, 2),
        Duration::dotted(NoteValue::Half, 1),
    );
    high.fermata = Some(Fermata::default());
    voice.events.push(Event::Chord(high));
    lower.voices.push(voice);

    // A beam crossing the gap in the next bar takes the gap out of the rows'
    // column-by-column fit, so the first bar's row is centred in whatever the
    // staves leave it.
    let mut crossing = Measure::new(2);
    crossing.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    for (index, (step, octave)) in [(Step::C, 5), (Step::C, 3), (Step::D, 3), (Step::E, 5)]
        .into_iter()
        .enumerate()
    {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Eighth),
        );
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            3 => BeamAction::End,
            _ => BeamAction::Continue,
        }];
        if (1..3).contains(&index) {
            chord.staff_shift = 1;
        }
        voice.events.push(Event::Chord(chord));
    }
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Half))));
    crossing.voices.push(voice);
    let mut below = Measure::new(2);
    below.right_barline = Barline::Final;
    let mut voice = Voice::new(1);
    voice
        .events
        .push(Event::Rest(Rest::new(Duration::new(NoteValue::Whole))));
    below.voices.push(voice);

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            name: Some("Piano".into()),
            staves: vec![
                Staff::new(vec![upper, crossing]),
                Staff::new(vec![lower, below]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn a_squeezed_dynamic_is_slid_off_the_notehead_it_would_land_on() {
    let font = font_or_skip!();
    let score = squeezed_dynamic_over_a_low_note_score();
    let mut opts = options();
    opts.system.staff_gap = 4.5;
    let layout = engrave(&score, &font, &NominalText, &opts);
    let metrics = Metrics::new(&font, &NominalText);
    let system = &layout.pages[0].systems[0];

    let chord = chord_at(&score, 0, 0, 0, 1);
    let source = Source::attached(chord.id, Attached::Direction, 0);
    let mut dynamic: Option<Rect> = None;
    for mark in Layout::page_marks(&layout.pages[0]) {
        if mark.role() != MarkRole::Direction || mark.source != Some(source) {
            continue;
        }
        let rect = bounds(mark, &metrics);
        dynamic = Some(dynamic.map_or(rect, |acc| {
            Rect::new(
                acc.left.min(rect.left),
                acc.top.min(rect.top),
                acc.right.max(rect.right),
                acc.bottom.max(rect.bottom),
            )
        }));
    }
    let dynamic = dynamic.expect("the sf is drawn");

    let ink: Vec<(MarkRole, Rect)> = system
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.marks)
        .filter(|mark| {
            matches!(
                mark.role(),
                MarkRole::Notehead | MarkRole::LedgerLine | MarkRole::Stem
            )
        })
        .map(|mark| (mark.role(), bounds(mark, &metrics)))
        .collect();
    assert!(
        ink.iter().any(|(role, _)| *role == MarkRole::LedgerLine),
        "the low note should hang on ledger lines"
    );
    for (role, rect) in &ink {
        assert!(
            !(dynamic.left < rect.right
                && rect.left < dynamic.right
                && dynamic.top < rect.bottom
                && rect.top < dynamic.bottom),
            "the squeezed dynamic should clear every {role:?}: {dynamic:?} vs {rect:?}"
        );
    }
}

/// Ornaments on the notes under slurs: one slur over four ornaments, a slur
/// below, one slur inside another, and a trill line under a slur.
fn ornament_slurs_score() -> Score {
    let ornamented = |step, octave, kind| {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.ornament = Some(Ornament::new(kind));
        chord
    };
    let measure = |number, chords: Vec<Chord>| {
        let mut measure = Measure::new(number);
        let mut voice = Voice::new(1);
        voice.events = chords.into_iter().map(Event::Chord).collect();
        measure.voices.push(voice);
        measure
    };

    let mut mordent = ornamented(Step::F, 5, OrnamentKind::Mordent);
    mordent.ornament = Some(Ornament {
        accidental_above: Some(Accidental::Sharp),
        ..Ornament::new(OrnamentKind::Mordent)
    });
    mordent.fermata = Some(Fermata::default());
    let mut first = measure(
        1,
        vec![
            ornamented(Step::B, 4, OrnamentKind::Turn),
            ornamented(Step::D, 5, OrnamentKind::Trill),
            mordent,
            ornamented(Step::A, 5, OrnamentKind::Turn),
        ],
    );
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.time = Some(TimeSignature::new(4, 4));

    let below = |step| {
        let mut chord = ornamented(step, 4, OrnamentKind::Turn);
        chord.ornament = Some(Ornament {
            placement: Some(Placement::Below),
            ..Ornament::new(OrnamentKind::Turn)
        });
        chord
    };
    let second = measure(
        2,
        vec![
            below(Step::G),
            below(Step::F),
            below(Step::E),
            below(Step::G),
        ],
    );
    let third = measure(
        3,
        vec![
            ornamented(Step::B, 4, OrnamentKind::Mordent),
            ornamented(Step::C, 5, OrnamentKind::Turn),
            ornamented(Step::D, 5, OrnamentKind::Turn),
            ornamented(Step::B, 4, OrnamentKind::Mordent),
        ],
    );
    let mut fourth = measure(
        4,
        [Step::G, Step::A, Step::B, Step::C]
            .into_iter()
            .map(|step| Chord::single(Pitch::new(step, 0, 4), Duration::new(NoteValue::Quarter)))
            .collect(),
    );
    if let Event::Chord(chord) = &mut fourth.voices[0].events[1] {
        chord.ornament = Some(Ornament::new(OrnamentKind::Trill));
    }
    fourth.right_barline = Barline::Final;

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third, fourth])],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 3));
    span(&mut score, SpannerKind::Slur, (0, 1, 0, 0), (0, 1, 0, 3));
    let spanners = &mut score.parts[0].spanners;
    spanners.last_mut().expect("just added").placement = Some(Placement::Below);
    span(&mut score, SpannerKind::Slur, (0, 2, 0, 0), (0, 2, 0, 3));
    span(&mut score, SpannerKind::Slur, (0, 2, 0, 1), (0, 2, 0, 2));
    span(&mut score, SpannerKind::Slur, (0, 3, 0, 0), (0, 3, 0, 3));
    span(
        &mut score,
        SpannerKind::TrillLine,
        (0, 3, 0, 1),
        (0, 3, 0, 2),
    );
    score
}

/// Points along both cubics of every slur on `staff`.
fn slur_points(staff: &StaffLayout) -> Vec<Point> {
    let mut points = Vec::new();
    for mark in &staff.marks {
        let (MarkRole::Slur, MarkKind::Path(shape)) = (mark.role(), &mark.kind) else {
            continue;
        };
        let mut from = Point::new(0.0, 0.0);
        for command in &shape.path.commands {
            match *command {
                PathCommand::MoveTo(to) => from = to,
                PathCommand::CubicTo {
                    control1,
                    control2,
                    to,
                } => {
                    for step in 0..=400 {
                        let t = step as f32 / 400.0;
                        let u = 1.0 - t;
                        let at = |a: f32, b: f32, c: f32, d: f32| {
                            u * u * u * a
                                + 3.0 * u * u * t * b
                                + 3.0 * u * t * t * c
                                + t * t * t * d
                        };
                        points.push(Point::new(
                            at(from.x, control1.x, control2.x, to.x),
                            at(from.y, control1.y, control2.y, to.y),
                        ));
                    }
                    from = to;
                }
                _ => {}
            }
        }
    }
    points
}

/// Ornaments stand outside the slurs over and under their notes: accidentals,
/// a fermata, and a trill's line go with them.
#[test]
fn ornaments_stand_outside_slurs() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = ornament_slurs_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let points = slur_points(staff);

    // Every slur under an ornament above its note passes under the ornament,
    // and over it for an ornament below.
    let clear = |mark: &Mark, above: bool| {
        let rect = bounds(mark, &metrics);
        for point in &points {
            if point.x < rect.left || point.x > rect.right {
                continue;
            }
            assert!(
                if above {
                    point.y > rect.bottom
                } else {
                    point.y < rect.top
                },
                "a slur at y {} is not {} the ornament in {rect:?}",
                point.y,
                if above { "under" } else { "over" },
            );
        }
    };
    for (measure, events, above) in [
        (0, 0..4, true),
        (1, 0..4, false),
        (2, 0..4, true),
        (3, 1..2, true),
    ] {
        for event in events {
            let chord = chord_at(&score, 0, measure, 0, event);
            for mark in marks_of(staff, MarkRole::Ornament, chord.id) {
                clear(mark, above);
            }
        }
    }

    // A fermata stays on top of its ornament and the accidental on it.
    let mordent = chord_at(&score, 0, 0, 0, 2);
    let fermata = bounds(mark_of(staff, MarkRole::Fermata, mordent.id), &metrics);
    for mark in marks_of(staff, MarkRole::Ornament, mordent.id) {
        assert!(fermata.bottom < bounds(mark, &metrics).top);
    }

    // The trill's line is level with its `tr`, and both are clear of the slur.
    let trill = chord_at(&score, 0, 3, 0, 1);
    let tr = bounds(mark_of(staff, MarkRole::Ornament, trill.id), &metrics);
    let line = score.parts[0]
        .spanners
        .iter()
        .find(|spanner| spanner.kind == SpannerKind::TrillLine)
        .expect("the score has a trill line");
    let wiggles: Vec<&Mark> = layout.pages[0].systems[0].staves[0]
        .marks
        .iter()
        .filter(|mark| mark.source == Some(Source::new(line.id)))
        .collect();
    assert!(!wiggles.is_empty());
    for wiggle in wiggles {
        clear(wiggle, true);
        let wiggle = bounds(wiggle, &metrics);
        let off = (wiggle.top + wiggle.bottom) - (tr.top + tr.bottom);
        assert!(off.abs() < 0.02, "the line left its tr by {off}");
    }

    // The slurs take their shape from the notes alone. The system may sit
    // lower on the page, so heights are taken from the staff.
    let mut plain = ornament_slurs_score();
    for event in plain.parts[0].staves[0]
        .measures
        .iter_mut()
        .flat_map(|measure| &mut measure.voices[0].events)
    {
        if let Event::Chord(chord) = event {
            chord.ornament = None;
            chord.fermata = None;
        }
    }
    let plain = engrave(&plain, &font, &NominalText, &options());
    let plain = &plain.pages[0].systems[0].staves[0];
    let unadorned = slur_points(plain);
    assert_eq!(unadorned.len(), points.len());
    for (with, without) in points.iter().zip(unadorned) {
        let moved = (with.y - staff.top) - (without.y - plain.top);
        assert!(
            (with.x - without.x).abs() < 0.01 && moved.abs() < 0.01,
            "a slur changed shape: {with:?} against {without:?}"
        );
    }
}

/// What stands above an ornament moved out past a slur makes room for it, and
/// for the fermata that went with it.
#[test]
fn an_octave_line_clears_an_ornament_moved_past_a_slur() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut measure = Measure::new(1);
    measure.attributes.clef = Some(Clef::TREBLE);
    measure.attributes.time = Some(TimeSignature::new(4, 4));
    let mut voice = Voice::new(1);
    // A low note between two high ones: the turn has far to go to get past
    // the slur.
    for octave in [7, 6, 6, 7] {
        let mut chord = Chord::single(
            Pitch::new(Step::C, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.stem = StemDirection::Down;
        voice.events.push(Event::Chord(chord));
    }
    if let Event::Chord(chord) = &mut voice.events[1] {
        chord.ornament = Some(Ornament::new(OrnamentKind::Turn));
        chord.fermata = Some(Fermata::default());
    }
    measure.voices.push(voice);
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![measure])],
        ..Score::default()
    };
    span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 3));
    span(
        &mut score,
        SpannerKind::OctaveLine { octaves: 1 },
        (0, 0, 0, 0),
        (0, 0, 0, 3),
    );

    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];
    let chord = chord_at(&score, 0, 0, 0, 1);
    let turn = bounds(mark_of(staff, MarkRole::Ornament, chord.id), &metrics);
    let slur = slur_points(staff);
    assert!(
        slur.iter()
            .all(|point| point.x < turn.left || point.x > turn.right || point.y > turn.bottom),
        "the turn is not outside the slur"
    );
    let fermata = bounds(mark_of(staff, MarkRole::Fermata, chord.id), &metrics);
    assert!(fermata.bottom < turn.top);
    let line: Vec<Rect> = staff
        .measures
        .iter()
        .flat_map(|measure| &measure.marks)
        .chain(&staff.marks)
        .filter(|mark| mark.role() == MarkRole::OctaveLine)
        .map(|mark| bounds(mark, &metrics))
        .filter(|rect| rect.left < turn.right && rect.right > turn.left)
        .collect();
    assert!(!line.is_empty());
    for rect in line {
        assert!(
            rect.bottom < fermata.top,
            "{rect:?} is on the fermata {fermata:?}"
        );
    }
}

/// A slur passing clear over a note leaves no ornament inside it, while one
/// beginning or ending on the note leaves a clear ornament where it was.
#[test]
fn an_ornament_of_an_inner_note_goes_outside_a_slur_passing_well_over_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = |slurred: bool| {
        let mut measure = Measure::new(1);
        measure.attributes.clef = Some(Clef::TREBLE);
        measure.attributes.time = Some(TimeSignature::new(4, 4));
        let mut voice = Voice::new(1);
        for (step, octave) in [(Step::C, 6), (Step::C, 4), (Step::C, 4), (Step::C, 6)] {
            let mut chord = Chord::single(
                Pitch::new(step, 0, octave),
                Duration::new(NoteValue::Quarter),
            );
            chord.stem = StemDirection::Down;
            voice.events.push(Event::Chord(chord));
        }
        if let Event::Chord(chord) = &mut voice.events[1] {
            chord.ornament = Some(Ornament::new(OrnamentKind::Turn));
        }
        measure.voices.push(voice);
        let mut score = Score {
            info: ScoreInfo::default(),
            parts: vec![part(vec![measure])],
            ..Score::default()
        };
        if slurred {
            span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 3));
        }
        score.assign_ids();
        score
    };
    let turn = |score: &Score| {
        let layout = engrave(score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let chord = chord_at(score, 0, 0, 0, 1);
        (
            bounds(mark_of(staff, MarkRole::Ornament, chord.id), &metrics),
            slur_points(staff),
        )
    };
    let (alone, _) = turn(&score(false));
    let (slurred, points) = turn(&score(true));
    assert!(slurred.bottom < alone.bottom, "the turn did not move");
    for point in points {
        assert!(point.x < slurred.left || point.x > slurred.right || point.y > slurred.bottom);
    }
}

/// Bars of quarter notes, each beat carrying the sign-pedal marks `pedals`
/// gives it as (kind, offset from the beat).
fn sign_pedal_score(bars: &[[Vec<(DirectionKind, Beats)>; 4]]) -> Score {
    let measures = bars
        .iter()
        .enumerate()
        .map(|(index, beats)| {
            let mut measure = Measure::new(index as u32 + 1);
            if index == 0 {
                measure.attributes.clef = Some(Clef::BASS);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            }
            let mut voice = Voice::new(1);
            for pedals in beats {
                let mut chord =
                    Chord::single(Pitch::new(Step::C, 0, 3), Duration::new(NoteValue::Quarter));
                chord.directions = pedals
                    .iter()
                    .map(|(kind, offset)| Direction {
                        kind: kind.clone(),
                        placement: Some(Placement::Below),
                        source_height: None,
                        offset: *offset,
                        shift: 0,
                        align: None,
                    })
                    .collect();
                voice.events.push(Event::Chord(chord));
            }
            measure.voices.push(voice);
            measure
        })
        .collect();
    Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    }
}

/// The boxes of every pedal sign of each system, left to right.
fn pedal_signs(layout: &Layout, metrics: &Metrics) -> Vec<(&'static str, Rect)> {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| {
            let mut signs: Vec<(&'static str, Rect)> = system.staves[0]
                .marks
                .iter()
                .filter(|mark| mark.role() == MarkRole::Pedal)
                .map(|mark| (glyph_name(mark), bounds(mark, metrics)))
                .collect();
            signs.sort_by(|a, b| a.1.left.total_cmp(&b.1.left));
            signs
        })
        .collect()
}

/// Every sign stands clear of the one before it on its system.
fn assert_signs_apart(signs: &[(&'static str, Rect)]) {
    for pair in signs.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        // Signs of different rows share no height.
        let one_row = before.1.top < after.1.bottom && after.1.top < before.1.bottom;
        assert!(
            !one_row || before.1.right <= after.1.left,
            "{before:?} is printed over {after:?}"
        );
    }
}

fn down(offset: Beats) -> (DirectionKind, Beats) {
    (DirectionKind::PedalDown { line: false }, offset)
}

fn up(offset: Beats) -> (DirectionKind, Beats) {
    (DirectionKind::PedalUp, offset)
}

/// Pedals retaken on every beat are spaced so that each star and word stand
/// clear of their neighbours, over the barlines and between columns too.
#[test]
fn pedals_changed_on_every_beat_get_room() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let on = Beats::from_integer(0);
    let beat = || vec![down(on)];
    let bar = || [beat(), beat(), beat(), beat()];
    // Changes half way through a note fall between two columns.
    let between = || {
        [
            vec![down(on), down(Beats::new(1, 8))],
            beat(),
            beat(),
            vec![down(on), down(Beats::new(1, 8))],
        ]
    };
    for bars in [
        [bar(), bar(), bar(), bar(), bar(), bar()],
        [between(), between(), bar(), between(), bar(), between()],
    ] {
        let score = sign_pedal_score(&bars);
        let layout = engrave(&score, &font, &NominalText, &options());
        let signs = pedal_signs(&layout, &metrics);
        let downs = bars.iter().flatten().flatten().count();
        let words = signs
            .iter()
            .filter(|(glyph, _)| *glyph == "keyboardPedalPed")
            .count();
        assert_eq!(words, downs);
        assert_signs_apart(&signs);
    }
}

/// A release written soon after its pedal goes down moves its star off the
/// word, without widening the bar.
#[test]
fn a_star_released_soon_after_its_pedal_moves_off_the_word() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let on = Beats::from_integer(0);
    let score = sign_pedal_score(&[
        [
            vec![down(on), up(Beats::new(1, 16))],
            vec![],
            vec![],
            vec![],
        ],
        [
            vec![down(on), up(Beats::new(1, 16))],
            vec![],
            vec![],
            vec![],
        ],
    ]);
    let layout = engrave(&score, &font, &NominalText, &options());
    assert_signs_apart(&pedal_signs(&layout, &metrics));
    assert_eq!(
        column_places(&layout),
        column_places(&engrave(
            &sign_pedal_score(&[Default::default(), Default::default()]),
            &font,
            &NominalText,
            &options(),
        ))
    );
}

/// One pedal to a bar already has room, and moves no note.
#[test]
fn a_pedal_a_bar_leaves_the_spacing_alone() {
    let font = font_or_skip!();
    let on = Beats::from_integer(0);
    let bar = || [vec![down(on)], vec![], vec![], vec![up(Beats::new(1, 4))]];
    let options = EngraveOptions {
        system: SystemStyle {
            justify_last: false,
            ..options().system
        },
        ..options()
    };
    let pedalled = sign_pedal_score(&[bar(), bar(), bar()]);
    let plain = sign_pedal_score(&[Default::default(), Default::default(), Default::default()]);
    assert_eq!(
        column_places(&engrave(&pedalled, &font, &NominalText, &options)),
        column_places(&engrave(&plain, &font, &NominalText, &options))
    );
}

fn column_places(layout: &Layout) -> Vec<f32> {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.staves[0].measures)
        .flat_map(|measure| measure.columns.iter().map(|column| column.x))
        .collect()
}

/// Two voices on one staff, ornaments on both. In the second bar the upper
/// voice rests, and the lower voice states a side for one of its ornaments;
/// in the third there is one voice; in the fourth the upper voice's stem
/// points down.
fn two_voice_ornaments_score() -> Score {
    let chord = |step, octave, ornament: Option<Ornament>| {
        let mut chord = Chord::single(
            Pitch::new(step, 0, octave),
            Duration::new(NoteValue::Quarter),
        );
        chord.ornament = ornament;
        chord
    };
    let turn = || Some(Ornament::new(OrnamentKind::Turn));
    let trill = || {
        Some(Ornament {
            accidental_above: Some(Accidental::Flat),
            ..Ornament::new(OrnamentKind::Trill)
        })
    };
    let measure = |number, voices: Vec<Vec<Event>>| {
        let mut measure = Measure::new(number);
        for (index, events) in voices.into_iter().enumerate() {
            let mut voice = Voice::new(index as u8 + 1);
            voice.events = events;
            measure.voices.push(voice);
        }
        measure
    };
    let quarters = |chords: [Chord; 4]| chords.into_iter().map(Event::Chord).collect::<Vec<_>>();

    let mut first = measure(
        1,
        vec![
            quarters([
                chord(Step::E, 5, turn()),
                chord(Step::F, 5, None),
                chord(Step::E, 5, None),
                chord(Step::F, 5, None),
            ]),
            quarters([
                chord(Step::G, 4, turn()),
                chord(Step::A, 4, trill()),
                chord(Step::G, 4, None),
                chord(Step::F, 4, Some(Ornament::new(OrnamentKind::DelayedTurn))),
            ]),
        ],
    );
    first.attributes.clef = Some(Clef::TREBLE);
    first.attributes.time = Some(TimeSignature::new(4, 4));

    let stated = Some(Ornament {
        placement: Some(Placement::Above),
        ..Ornament::new(OrnamentKind::Turn)
    });
    let second = measure(
        2,
        vec![
            (0..4)
                .map(|_| Event::Rest(Rest::new(Duration::new(NoteValue::Quarter))))
                .collect(),
            quarters([
                chord(Step::G, 4, turn()),
                chord(Step::A, 4, stated),
                chord(Step::G, 4, None),
                chord(Step::F, 4, None),
            ]),
        ],
    );
    let third = measure(
        3,
        vec![quarters([
            chord(Step::E, 5, turn()),
            chord(Step::D, 5, None),
            chord(Step::C, 5, None),
            chord(Step::D, 5, None),
        ])],
    );
    let mut turned = chord(Step::E, 5, turn());
    turned.stem = StemDirection::Down;
    let mut fourth = measure(
        4,
        vec![
            vec![Event::Chord(turned)],
            vec![Event::Chord(chord(Step::G, 4, None))],
        ],
    );
    fourth.right_barline = Barline::Final;

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![first, second, third, fourth])],
        ..Score::default()
    };
    span(
        &mut score,
        SpannerKind::TrillLine,
        (0, 0, 1, 1),
        (0, 0, 1, 2),
    );
    score
}

/// Where two voices are written at once, the one with stems down has its
/// ornaments, their accidentals and its trill lines under its notes.
#[test]
fn a_lower_voice_takes_its_ornaments_below() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = two_voice_ornaments_score();
    let layout = engrave(&score, &font, &NominalText, &options());
    let staff = &layout.pages[0].systems[0].staves[0];

    let ornaments = |measure, voice, event| {
        let chord = chord_at(&score, 0, measure, voice, event);
        let head = notehead_position(staff, chord.notes[0].id).y;
        let marks: Vec<(&str, Rect)> = marks_of(staff, MarkRole::Ornament, chord.id)
            .into_iter()
            .map(|mark| (glyph_name(mark), bounds(mark, &metrics)))
            .collect();
        assert!(!marks.is_empty());
        (head, marks)
    };
    let below = |measure, voice, event| {
        let (head, marks) = ornaments(measure, voice, event);
        for (glyph, rect) in marks {
            assert!(rect.top > head, "{glyph} is not below its note");
            assert!(rect.top > staff.top + 4.0, "{glyph} is not below the staff");
        }
    };
    let above = |measure, voice, event| {
        let (head, marks) = ornaments(measure, voice, event);
        for (glyph, rect) in marks {
            assert!(rect.bottom < head, "{glyph} is not above its note");
        }
    };

    above(0, 0, 0);
    below(0, 1, 0);
    below(0, 1, 1);
    below(0, 1, 3);
    below(1, 1, 0);
    above(1, 1, 1);
    above(2, 0, 0);
    above(3, 0, 0);

    // The accidental stands between the note and the trill, as it does under
    // an ornament above.
    let (_, marks) = ornaments(0, 1, 1);
    let [flat, tr] = ["accidentalFlat", "ornamentTrill"].map(|wanted| {
        marks
            .iter()
            .find(|(glyph, _)| *glyph == wanted)
            .expect("both are drawn")
            .1
    });
    assert!(flat.bottom < tr.top);

    let line = score.parts[0].spanners[0].id;
    let wiggles: Vec<Rect> = staff
        .marks
        .iter()
        .filter(|mark| mark.source == Some(Source::new(line)))
        .map(|mark| bounds(mark, &metrics))
        .collect();
    assert!(!wiggles.is_empty());
    for wiggle in wiggles {
        let off = (wiggle.top + wiggle.bottom) - (tr.top + tr.bottom);
        assert!(off.abs() < 0.02, "the line left its tr by {off}");
        assert!(wiggle.left > tr.right);
    }
}

/// The bar numbers of each system, page by page, of `score` under `opts`.
fn bars_drawn(score: &Score, font: &SmuflFont, opts: &EngraveOptions) -> Vec<Vec<Vec<u32>>> {
    measure_numbers_by_page(&engrave(score, font, &NominalText, opts))
}

/// A break a part holds for itself shows in that part's view alone, and the
/// score's breaks and staff sizes stay out of every part's view.
#[test]
fn a_part_follows_its_own_breaks_and_no_one_else_does() {
    let font = font_or_skip!();
    let mut score = narrow_measure_score(4);
    score.parts.push(narrow_measure_score(4).parts.remove(0));
    score.assign_ids();
    let (first, other) = (score.parts[0].id, score.parts[1].id);
    let mut opts = options();
    opts.rests.consolidate = false;

    let one_line = vec![vec![vec![1, 2, 3, 4]]];
    let two_lines = vec![vec![vec![1, 2], vec![3, 4]]];

    let mut parted = score.clone();
    parted.parts[0].staves[0].measures[2].part_break = Some(Break::System);
    assert_eq!(bars_drawn(&parted, &font, &opts), one_line);
    assert_eq!(bars_drawn(&parted, &font, &opts.for_part(other)), one_line);
    assert_eq!(bars_drawn(&parted, &font, &opts.for_part(first)), two_lines);

    let mut scored = score.clone();
    let marked = &mut scored.parts[0].staves[0].measures[2];
    marked.system_break = Some(Break::Page);
    marked.staff_size = Some(8000);
    assert_eq!(bars_drawn(&scored, &font, &opts).len(), 2);
    assert_eq!(bars_drawn(&scored, &font, &opts.for_part(first)), one_line);

    let mut never = score.clone();
    never.parts[0].staves[0].measures[2].system_break = Some(Break::Never);
    assert_eq!(bars_drawn(&never, &font, &opts), one_line);
}

/// A piano and a cello over eight bars, two to a system. Each of `switches` is
/// a bar of the piano, counted from 0, that states a change of instrument, with
/// that short name.
fn switched_score(switches: &[(usize, Option<&str>)]) -> Score {
    let staff = || {
        let measures = (1..=8).map(|number| {
            let mut measure = Measure::new(number);
            if number == 1 {
                measure.attributes.clef = Some(Clef::TREBLE);
                measure.attributes.time = Some(TimeSignature::new(4, 4));
            } else if number % 2 == 1 {
                measure.system_break = Some(Break::System);
            }
            let mut voice = Voice::new(1);
            voice.events.push(note(Step::B, 4, NoteValue::Whole));
            measure.voices.push(voice);
            measure
        });
        Staff::new(measures.collect())
    };
    let named = |name: &str, short: &str, staves: Vec<Staff>| Part {
        source_id: name.into(),
        name: Some(name.into()),
        abbreviation: Some(short.into()),
        staves,
        ..Part::default()
    };
    let mut score = Score {
        parts: vec![
            named("Piano", "Pno.", vec![staff(), staff()]),
            named("Cello", "Vc.", vec![staff()]),
        ],
        ..Score::default()
    };
    for staff in &mut score.parts[0].staves {
        for &(bar, short) in switches {
            staff.measures[bar].attributes.switch = Some(otofu_model::InstrumentSwitch {
                short: short.map(str::to_owned),
                ..Default::default()
            });
        }
    }
    score.assign_ids();
    score
}

fn switch_options() -> EngraveOptions {
    let mut opts = options();
    opts.part_names.show = PartNames::Always;
    opts
}

/// The part names beside each system, with what each names.
fn names_by_system(score: &Score, font: &SmuflFont) -> Vec<Vec<(Source, String)>> {
    engrave(score, font, &NominalText, &switch_options())
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .map(|system| {
            system
                .marks()
                .filter_map(|mark| match (&mark.kind, mark.source) {
                    (MarkKind::Text(text), Some(source)) if text.role == MarkRole::PartName => {
                        Some((source, text.content.clone()))
                    }
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn switch_names_the_systems_under_it() {
    let font = font_or_skip!();
    // One change inside the second system, which keeps the name it opened
    // under, and one at the head of the fourth.
    let score = switched_score(&[(3, Some("Cel.")), (6, Some("Hpd."))]);
    let (piano, cello) = (score.parts[0].id, score.parts[1].id);
    let stated = |bar: usize| score.parts[0].staves[0].measures[bar].id;
    let short = |id: Id, text: &str| (Source::nth(id, Part::ABBREVIATION), text.to_owned());

    assert_eq!(
        names_by_system(&score, &font),
        [
            vec![
                (Source::nth(piano, Part::NAME), "Piano".to_owned()),
                (Source::nth(cello, Part::NAME), "Cello".to_owned()),
            ],
            vec![short(piano, "Pno."), short(cello, "Vc.")],
            // The two staves of the piano share the one name, which is that of
            // the first staff's measure.
            vec![short(stated(3), "Cel."), short(cello, "Vc.")],
            vec![short(stated(6), "Hpd."), short(cello, "Vc.")],
        ]
    );
}

#[test]
fn switch_widens_the_indent_for_its_name() {
    let font = font_or_skip!();
    let lefts = |score: &Score| -> Vec<f32> {
        engrave(score, &font, &NominalText, &switch_options())
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .map(|system| system.left)
            .collect()
    };
    let long = "Contrabass Clarinet";
    let plain = lefts(&switched_score(&[]));
    let switched = lefts(&switched_score(&[(6, Some(long))]));
    let mut renamed = switched_score(&[]);
    renamed.parts[0].abbreviation = Some(long.into());

    // Every later system makes the room, those before the change included,
    // as it would for a part that had the long name from the start.
    assert!(switched[1] > plain[1], "{switched:?} {plain:?}");
    assert_eq!(switched, lefts(&renamed));
    // The widest name counts, not the last one.
    assert_eq!(lefts(&switched_score(&[(2, Some("P."))])), plain);
    assert_eq!(
        lefts(&switched_score(&[(2, Some(long)), (6, Some("P."))])),
        switched
    );

    // A name that is not printed takes no room.
    let mut hidden = switched_score(&[]);
    hidden.parts[0].print_abbreviation = false;
    let mut hidden_switched = switched_score(&[(6, Some(long))]);
    hidden_switched.parts[0].print_abbreviation = false;
    assert_eq!(lefts(&hidden_switched), lefts(&hidden));
}

#[test]
fn switch_without_a_short_name_keeps_the_parts() {
    let font = font_or_skip!();
    // What stands beside the piano on each system after the first.
    let later = |score: &Score| -> Vec<Vec<(Source, String)>> {
        names_by_system(score, &font)[1..]
            .iter()
            .map(|names| {
                let mut names = names.clone();
                names.retain(|(_, text)| text != "Vc.");
                names
            })
            .collect()
    };
    let score = switched_score(&[(2, Some("Cel.")), (4, None), (6, Some(""))]);
    let piano = score.parts[0].id;
    let stated = |bar: usize| score.parts[0].staves[0].measures[bar].id;
    let short = |id: Id, text: &str| vec![(Source::nth(id, Part::ABBREVIATION), text.to_owned())];
    // The part's own name under a change is still that change's to retype.
    assert_eq!(
        later(&score),
        [
            short(stated(2), "Cel."),
            short(stated(4), "Pno."),
            Vec::new()
        ]
    );

    // A part that prints no short name prints none under a change either.
    let mut unnamed = switched_score(&[(2, Some("Cel."))]);
    unnamed.parts[0].abbreviation = None;
    assert_eq!(later(&unnamed), vec![Vec::new(); 3]);
    let mut hidden = switched_score(&[(2, Some("Cel."))]);
    hidden.parts[0].print_abbreviation = false;
    assert_eq!(later(&hidden), vec![Vec::new(); 3]);

    // A part view prints no names beside its systems, a change or not.
    let view = switch_options().for_part(piano);
    let layout = engrave(&score, &font, &NominalText, &view);
    assert!(
        layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .flat_map(|system| system.marks())
            .all(|mark| mark.role() != MarkRole::PartName)
    );
}

#[test]
fn switch_parts_a_gathered_rest() {
    let font = font_or_skip!();
    let mut score = switched_score(&[(4, None)]);
    let staves = score.parts.iter_mut().flat_map(|part| &mut part.staves);
    for measure in staves.flat_map(|staff| &mut staff.measures) {
        measure.system_break = None;
        measure.voices[0].events = vec![Event::Rest(Rest::new(Duration::Measure))];
    }
    score.assign_ids();
    let opts = switch_options();
    assert!(opts.rests.consolidate, "premise: rests are gathered");
    // The first measure of each bar or gathered rest that is drawn.
    let drawn = |opts: &EngraveOptions| -> Vec<usize> {
        engrave(&score, &font, &NominalText, opts)
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .flat_map(|system| &system.staves[0].measures)
            .map(|measure| measure.index)
            .collect()
    };

    assert_eq!(drawn(&opts), [0, 4]);
    // A view of the other part has no change to show.
    assert_eq!(drawn(&opts.for_part(score.parts[1].id)), [0]);
}

#[test]
fn switch_key_is_announced_at_a_break() {
    let font = font_or_skip!();
    let mut score = switched_score(&[(2, Some("Cel."))]);
    for staff in &mut score.parts[0].staves {
        staff.measures[2].attributes.key = Some(Key::Fifths(2));
    }
    let stated = score.parts[0].staves[0].measures[2].id;
    let layout = engrave(&score, &font, &NominalText, &switch_options());
    let first = &layout.pages[0].systems[0];

    // The sharps at the end of the system before belong to the bar they
    // announce.
    let sharps = first
        .marks()
        .filter(|mark| {
            mark.role() == MarkRole::KeySignature && mark.source == Some(Source::new(stated))
        })
        .count();
    assert_eq!(sharps, 2);
}

const ARROWED_SIGNS: [Accidental; 6] = [
    Accidental::NaturalUp,
    Accidental::NaturalDown,
    Accidental::SharpUp,
    Accidental::SharpDown,
    Accidental::FlatUp,
    Accidental::FlatDown,
];

const UNARROWED_SIGNS: [Accidental; 9] = [
    Accidental::DoubleFlat,
    Accidental::Flat,
    Accidental::Natural,
    Accidental::Sharp,
    Accidental::DoubleSharp,
    Accidental::QuarterSharp,
    Accidental::ThreeQuarterSharp,
    Accidental::QuarterFlat,
    Accidental::ThreeQuarterFlat,
];

/// A note printing `sign`, at the pitch the sign names.
fn signed(step: Step, octave: i8, sign: Accidental) -> Note {
    let mut note = Note::new(Pitch::altered(step, sign.quarters(), octave));
    note.accidental = Some(sign);
    note
}

fn parenthesised(step: Step, octave: i8, sign: Accidental) -> Note {
    let mut note = signed(step, octave, sign);
    note.accidental_parentheses = true;
    note
}

fn chord_of(duration: Duration, notes: Vec<Note>) -> Chord {
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), duration);
    chord.notes = notes;
    chord
}

fn quarter_chord(notes: Vec<Note>) -> Event {
    Event::Chord(chord_of(Duration::new(NoteValue::Quarter), notes))
}

/// Every quarter-tone sign, wherever a sign can stand.
fn quarter_tone_score() -> Score {
    use Accidental::{
        DoubleFlat, DoubleSharp, Flat, FlatDown, FlatUp, NaturalDown, NaturalUp, QuarterFlat,
        QuarterSharp, Sharp, SharpDown, SharpUp, ThreeQuarterFlat, ThreeQuarterSharp,
    };
    use Step::{A, B, C, D, E, F, G};

    let one = |step, octave, sign| quarter_chord(vec![signed(step, octave, sign)]);
    let two = |low: (Step, i8, Accidental), high: (Step, i8, Accidental)| {
        quarter_chord(vec![
            signed(low.0, low.1, low.2),
            signed(high.0, high.1, high.2),
        ])
    };
    let over_a_head = |step, high: (Step, i8, Accidental)| {
        quarter_chord(vec![
            Note::new(Pitch::new(step, 0, 4)),
            signed(high.0, high.1, high.2),
        ])
    };
    let plain = |step, octave, duration| {
        Event::Chord(chord_of(
            duration,
            vec![Note::new(Pitch::new(step, 0, octave))],
        ))
    };

    let rest = || Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));

    let mut bars: Vec<Vec<Event>> = vec![
        // Each sign alone, the first of each bar against its barline.
        vec![
            one(F, 4, QuarterSharp),
            one(G, 4, ThreeQuarterSharp),
            one(A, 4, QuarterFlat),
            one(B, 4, ThreeQuarterFlat),
            one(C, 5, NaturalUp),
        ],
        vec![
            one(A, 4, NaturalDown),
            one(C, 5, SharpUp),
            one(D, 5, SharpDown),
            one(E, 5, FlatUp),
            one(F, 5, FlatDown),
        ],
        // Seconds and thirds.
        vec![
            two((G, 4, NaturalDown), (A, 4, FlatUp)),
            two((A, 4, Sharp), (C, 5, SharpDown)),
            two((F, 4, DoubleSharp), (G, 4, NaturalUp)),
            two((C, 5, SharpUp), (E, 5, DoubleFlat)),
            two((E, 4, FlatDown), (G, 4, NaturalDown)),
        ],
        // Fourths to octaves, two of them over a plain head.
        vec![
            over_a_head(E, (A, 4, NaturalDown)),
            over_a_head(G, (B, 4, NaturalDown)),
            two((F, 4, FlatUp), (D, 5, SharpDown)),
            two((D, 4, SharpUp), (D, 5, FlatDown)),
            two((F, 4, Sharp), (C, 5, FlatUp)),
        ],
        // Stacks.
        vec![
            quarter_chord(vec![
                signed(E, 4, Flat),
                signed(G, 4, NaturalDown),
                signed(B, 4, FlatUp),
                signed(D, 5, Sharp),
                signed(F, 5, SharpDown),
            ]),
            two((F, 4, FlatUp), (A, 5, SharpDown)),
            two((E, 4, FlatUp), (C, 5, SharpDown)),
            quarter_chord(vec![
                signed(C, 4, DoubleSharp),
                signed(B, 4, SharpDown),
                signed(A, 5, DoubleFlat),
            ]),
            rest(),
        ],
    ];

    // Ledger lines.
    bars.push(vec![
        one(C, 6, SharpDown),
        one(A, 3, FlatUp),
        two((A, 5, NaturalDown), (B, 5, FlatUp)),
        two((F, 3, SharpUp), (A, 3, NaturalDown)),
        two((C, 6, FlatDown), (E, 6, NaturalUp)),
    ]);

    // Graces, cues and parentheses.
    let mut graced = chord_of(
        Duration::new(NoteValue::Quarter),
        vec![Note::new(Pitch::new(C, 0, 5))],
    );
    let mut grace = Grace::single(Pitch::new(B, 0, 4), NoteValue::Eighth);
    grace.notes = vec![signed(B, 4, NaturalDown)];
    graced.graces = vec![grace];
    let mut twice_graced = chord_of(
        Duration::new(NoteValue::Quarter),
        vec![signed(G, 4, SharpUp)],
    );
    let mut first = Grace::single(Pitch::new(F, 0, 4), NoteValue::Sixteenth);
    first.notes = vec![signed(F, 4, FlatUp)];
    twice_graced.graces = vec![
        first,
        Grace::single(Pitch::new(A, 0, 4), NoteValue::Sixteenth),
    ];
    let mut cue = chord_of(
        Duration::new(NoteValue::Quarter),
        vec![signed(E, 4, NaturalDown), signed(B, 4, SharpDown)],
    );
    cue.cue = true;
    bars.push(vec![
        Event::Chord(graced),
        Event::Chord(twice_graced),
        Event::Chord(cue),
        quarter_chord(vec![parenthesised(A, 4, NaturalDown)]),
        quarter_chord(vec![
            parenthesised(E, 4, FlatDown),
            parenthesised(G, 4, NaturalUp),
            parenthesised(C, 5, SharpUp),
        ]),
    ]);

    // Ornaments, whose signs stand over and under the note.
    let ornamented = |step, octave, kind, above, below| {
        let mut chord = chord_of(
            Duration::new(NoteValue::Quarter),
            vec![Note::new(Pitch::new(step, 0, octave))],
        );
        chord.ornament = Some(Ornament {
            accidental_above: above,
            accidental_below: below,
            ..Ornament::new(kind)
        });
        Event::Chord(chord)
    };
    bars.push(vec![
        ornamented(G, 4, OrnamentKind::Trill, Some(NaturalDown), None),
        ornamented(C, 5, OrnamentKind::Trill, Some(FlatUp), None),
        ornamented(E, 5, OrnamentKind::Trill, Some(SharpDown), None),
        ornamented(A, 4, OrnamentKind::Turn, Some(SharpUp), Some(FlatDown)),
        ornamented(
            B,
            4,
            OrnamentKind::Turn,
            Some(QuarterSharp),
            Some(ThreeQuarterFlat),
        ),
    ]);

    // Signs right after the dots of the note before.
    let dotted = Duration::dotted(NoteValue::Quarter, 1);
    let eighth = Duration::new(NoteValue::Eighth);
    bars.push(vec![
        plain(B, 4, dotted),
        Event::Chord(chord_of(eighth, vec![signed(B, 4, NaturalUp)])),
        Event::Chord(chord_of(
            dotted,
            vec![
                Note::new(Pitch::new(G, 0, 4)),
                Note::new(Pitch::new(D, 0, 5)),
            ],
        )),
        Event::Chord(chord_of(
            eighth,
            vec![signed(G, 4, FlatDown), signed(B, 4, SharpDown)],
        )),
        rest(),
    ]);

    // After a clef inside the bar.
    let mut low = chord_of(
        Duration::new(NoteValue::Quarter),
        vec![signed(E, 3, FlatUp)],
    );
    low.clef_change = Some(Clef::BASS);
    bars.push(vec![
        one(B, 4, QuarterFlat),
        Event::Chord(low),
        one(C, 3, NaturalUp),
        two((D, 3, NaturalDown), (F, 3, SharpDown)),
        rest(),
    ]);

    let mut measures: Vec<Measure> = bars
        .into_iter()
        .enumerate()
        .map(|(index, events)| {
            let mut measure = Measure::new(index as u32 + 1);
            let mut voice = Voice::new(1);
            voice.events = events;
            measure.voices.push(voice);
            measure
        })
        .collect();
    measures[0].attributes.clef = Some(Clef::TREBLE);
    measures[0].attributes.key = Some(Key::C_MAJOR);
    measures[0].attributes.time = Some(TimeSignature::new(5, 4));

    // Two voices, with a unison in two forms and seconds between the voices.
    let mut both = Measure::new(measures.len() as u32 + 1);
    both.attributes.clef = Some(Clef::TREBLE);
    let mut upper = Voice::new(1);
    upper.events = vec![
        one(C, 5, NaturalUp),
        one(E, 5, SharpDown),
        one(D, 5, FlatUp),
        one(G, 5, NaturalDown),
        two((B, 4, SharpDown), (D, 5, NaturalDown)),
    ];
    let mut lower = Voice::new(2);
    lower.events = vec![
        one(C, 5, QuarterSharp),
        one(A, 4, FlatDown),
        one(C, 5, SharpDown),
        one(E, 4, NaturalUp),
        two((G, 4, FlatUp), (A, 4, SharpUp)),
    ];
    both.voices = vec![upper, lower];
    measures.push(both);

    // Keys of quarter-tone signs, the second cancelling what it leaves alone.
    for (key, note) in [
        (
            vec![
                (F, QuarterSharp),
                (C, ThreeQuarterSharp),
                (G, NaturalUp),
                (D, SharpUp),
                (A, SharpDown),
                (B, QuarterFlat),
                (E, NaturalDown),
            ],
            one(G, 4, FlatDown),
        ),
        (
            vec![(B, FlatUp), (E, FlatDown), (A, ThreeQuarterFlat)],
            one(F, 4, NaturalDown),
        ),
    ] {
        let mut measure = Measure::new(measures.len() as u32 + 1);
        measure.attributes.key = Some(Key::Custom(key));
        let mut voice = Voice::new(1);
        // B as both keys have it, so it prints no sign.
        let kept = chord_of(
            Duration::new(NoteValue::Whole),
            vec![Note::new(Pitch::altered(B, -1, 4))],
        );
        voice.events = vec![note, Event::Chord(kept)];
        measure.voices.push(voice);
        measures.push(measure);
    }
    if let Some(last) = measures.last_mut() {
        last.right_barline = Barline::Final;
    }

    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// Every mark of one role, with the box of its ink.
fn inked<'a>(layout: &'a Layout, metrics: &Metrics, role: MarkRole) -> Vec<(&'a Mark, Rect)> {
    layout.pages[0]
        .systems
        .iter()
        .flat_map(|system| system.marks())
        .filter(|mark| mark.role() == role)
        .map(|mark| (mark, bounds(mark, metrics)))
        .collect()
}

/// Whether two boxes share a point, an edge included: signs that touch read as
/// one.
fn touching(a: Rect, b: Rect) -> bool {
    a.left < b.right + 1e-4
        && b.left < a.right + 1e-4
        && a.top < b.bottom + 1e-4
        && b.top < a.bottom + 1e-4
}

/// One chord of two signs, `apart` staff positions from the upper to the lower.
fn pair_score(upper: Accidental, lower: Accidental, apart: i32, parentheses: bool) -> Score {
    let at = staffpos::diatonic(&Note::new(Pitch::new(Step::G, 0, 5))) - apart;
    let mut notes = vec![
        signed(
            Step::from_diatonic_index(at.rem_euclid(7)),
            at.div_euclid(7) as i8,
            lower,
        ),
        signed(Step::G, 5, upper),
    ];
    for note in &mut notes {
        note.accidental_parentheses = parentheses;
    }
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(
            TimeSignature::new(1, 4),
            vec![quarter_chord(notes)],
        )])],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// Each sign of a [`pair_score`], the upper first: where its column ends, and
/// the box of its ink with any parentheses.
fn pair_signs(score: &Score, font: &SmuflFont) -> [(f32, Rect); 2] {
    let metrics = Metrics::new(font, &NominalText);
    let layout = engrave(score, font, &NominalText, &options());
    let marks = inked(&layout, &metrics, MarkRole::Accidental);
    let notes = &chord_at(score, 0, 0, 0, 0).notes;
    [&notes[1], &notes[0]].map(|note| {
        let own: Vec<_> = marks
            .iter()
            .filter(|(mark, _)| mark.source == Some(Source::new(note.id)))
            .collect();
        let ink = own
            .iter()
            .map(|(_, rect)| *rect)
            .reduce(|a, b| {
                Rect::new(
                    a.left.min(b.left),
                    a.top.min(b.top),
                    a.right.max(b.right),
                    a.bottom.max(b.bottom),
                )
            })
            .expect("the note prints a sign");
        // Signs of one column end their boxes at one place, whatever their
        // widths; the last mark is the sign itself or its right parenthesis.
        let end = own
            .iter()
            .filter_map(|(mark, _)| match &mark.kind {
                MarkKind::Glyph(glyph) => {
                    Some(glyph.position.x + metrics.accidental_sides(glyph.glyph).1)
                }
                _ => None,
            })
            .fold(f32::MIN, f32::max);
        (end, ink)
    })
}

#[test]
fn every_quarter_tone_glyph_is_in_the_font() {
    let font = font_or_skip!();
    for sign in ARROWED_SIGNS.into_iter().chain(UNARROWED_SIGNS) {
        let name = sign.glyph_name();
        assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
        assert!(font.bbox(name).is_some(), "{name} has no box");
    }
}

#[test]
fn quarter_tones_engrave_as_expected() {
    let font = font_or_skip!();
    check("quarter_tones", &quarter_tone_score(), &font);
}

#[test]
fn quarter_tone_signs_clear_each_other_in_a_column() {
    let font = font_or_skip!();
    let signs: Vec<_> = ARROWED_SIGNS.into_iter().chain(UNARROWED_SIGNS).collect();
    for &upper in &signs {
        for &lower in &signs {
            if upper.quarters() % 2 == 0 && lower.quarters() % 2 == 0 {
                continue;
            }
            for apart in 6..=10 {
                for parentheses in [false, true] {
                    let [(_, above), (_, below)] =
                        pair_signs(&pair_score(upper, lower, apart, parentheses), &font);
                    // Tip to tip, a hair's breadth would still read as one sign.
                    let closer = Rect {
                        bottom: above.bottom + 0.09,
                        ..above
                    };
                    assert!(
                        !touching(closer, below),
                        "{upper:?} over {lower:?}, {apart} apart, parentheses \
                         {parentheses}: {above:?} touches {below:?}"
                    );
                }
            }
            // No pair needs more than this, so it is not merely that these
            // signs never share a column.
            let [(above, _), (below, _)] = pair_signs(&pair_score(upper, lower, 10, false), &font);
            assert!(
                (above - below).abs() < 1e-3,
                "{upper:?} over {lower:?} take two columns 10 apart"
            );
        }
    }
}

#[test]
fn quarter_tone_arrow_clears_the_head_below() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for sign in ARROWED_SIGNS {
        for lower in [Step::G, Step::F] {
            let mut score = Score {
                info: ScoreInfo::default(),
                parts: vec![part(vec![treble_measure(
                    TimeSignature::new(1, 4),
                    vec![quarter_chord(vec![
                        Note::new(Pitch::new(lower, 0, 4)),
                        signed(Step::B, 4, sign),
                    ])],
                )])],
                ..Score::default()
            };
            score.assign_ids();
            let layout = engrave(&score, &font, &NominalText, &options());
            let [(_, drawn)] = inked(&layout, &metrics, MarkRole::Accidental)[..] else {
                panic!("one sign");
            };
            let heads = inked(&layout, &metrics, MarkRole::Notehead);
            assert_eq!(heads.len(), 2);
            for (_, head) in heads {
                assert!(
                    head.left - drawn.right > 0.15,
                    "{sign:?} over {lower:?}: {drawn:?} against {head:?}"
                );
            }
        }
    }
}

/// Beside the chord stacks, a sign is measured and placed for a grace, between
/// parentheses and in a key signature.
#[test]
fn quarter_tone_arrows_stay_inside_their_room() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for sign in ARROWED_SIGNS {
        let mut graced = chord_of(
            Duration::new(NoteValue::Quarter),
            vec![parenthesised(Step::A, 4, sign)],
        );
        let mut grace = Grace::single(Pitch::new(Step::B, 0, 4), NoteValue::Eighth);
        grace.notes = vec![signed(Step::B, 4, sign)];
        graced.graces = vec![grace];
        let mut measure = treble_measure(TimeSignature::new(1, 4), vec![Event::Chord(graced)]);
        measure.attributes.key = Some(Key::Custom(vec![(Step::F, sign), (Step::C, sign)]));
        let mut score = Score {
            info: ScoreInfo::default(),
            parts: vec![part(vec![measure])],
            ..Score::default()
        };
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());

        let key = inked(&layout, &metrics, MarkRole::KeySignature);
        let [(_, first), (_, second)] = key[..] else {
            panic!("two signs in the key");
        };
        assert!(second.left - first.right > 0.09, "{sign:?} in a key");

        let chord = chord_at(&score, 0, 0, 0, 0);
        let drawn = |role, id| {
            inked(&layout, &metrics, role)
                .into_iter()
                .filter(|(mark, _)| mark.source == Some(Source::new(id)))
                .map(|(_, rect)| rect)
                .collect::<Vec<_>>()
        };
        let grace_note = chord.graces[0].notes[0].id;
        let [grace_sign] = drawn(MarkRole::Accidental, grace_note)[..] else {
            panic!("one sign on the grace");
        };
        let [grace_head] = drawn(MarkRole::Notehead, grace_note)[..] else {
            panic!("one grace head");
        };
        assert!(grace_head.left > grace_sign.right, "{sign:?} on a grace");
        assert!(grace_sign.left > second.right, "{sign:?} after the key");

        let [left, inside, right] = drawn(MarkRole::Accidental, chord.notes[0].id)[..] else {
            panic!("a sign in two parentheses");
        };
        assert!(
            inside.left > left.right - 1e-4 && right.left > inside.right - 1e-4,
            "{sign:?} crosses a parenthesis"
        );
    }
}

#[test]
fn quarter_tone_signs_without_arrows_take_no_more_width_than_their_advance() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for sign in UNARROWED_SIGNS {
        let name = sign.glyph_name();
        assert_eq!(
            metrics.accidental_sides(name),
            (0.0, metrics.width(name)),
            "{sign:?} takes its advance and no more"
        );
    }
}

#[test]
fn plain_signs_share_a_column_a_sixth_apart() {
    let font = font_or_skip!();
    let plain: Vec<_> = UNARROWED_SIGNS
        .into_iter()
        .filter(|sign| sign.quarters() % 2 == 0)
        .collect();
    for apart in [5, 6] {
        for &upper in &plain {
            for &lower in &plain {
                let [(above, _), (below, _)] =
                    pair_signs(&pair_score(upper, lower, apart, false), &font);
                assert_eq!(
                    (above - below).abs() < 1e-3,
                    apart == 6,
                    "{upper:?} over {lower:?}, {apart} apart"
                );
            }
        }
    }
}

const SLIDES: [Articulation; 8] = [
    Articulation::Scoop,
    Articulation::Plop,
    Articulation::Doit(SlideLength::Short),
    Articulation::Doit(SlideLength::Medium),
    Articulation::Doit(SlideLength::Long),
    Articulation::Falloff(SlideLength::Short),
    Articulation::Falloff(SlideLength::Medium),
    Articulation::Falloff(SlideLength::Long),
];

const SCOOP: Articulation = Articulation::Scoop;
const PLOP: Articulation = Articulation::Plop;
const DOIT: Articulation = Articulation::Doit(SlideLength::Short);
const FALL: Articulation = Articulation::Falloff(SlideLength::Short);
const LONG_FALL: Articulation = Articulation::Falloff(SlideLength::Long);

/// A 4/4 score of `bars`, each a voice of its own list of events, with the
/// last barline final.
fn slide_bars(bars: Vec<Vec<Event>>) -> Score {
    let mut measures: Vec<Measure> = bars
        .into_iter()
        .map(|events| treble_measure(TimeSignature::new(4, 4), events))
        .collect();
    let last = measures.len() - 1;
    for (number, measure) in measures.iter_mut().enumerate() {
        measure.number = number as u32 + 1;
        if number < last {
            measure.right_barline = Barline::Regular;
        }
    }
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(measures)],
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// One event of `value` on each pitch of `pitches`, with `marks`; a sharp or
/// flat prints its sign.
fn slid(value: NoteValue, pitches: &[(Step, i8, i8)], marks: &[Articulation]) -> Event {
    let note = |&(step, alter, octave): &(Step, i8, i8)| {
        let mut note = Note::new(Pitch::new(step, alter, octave));
        note.accidental = match alter {
            1 => Some(Accidental::Sharp),
            -1 => Some(Accidental::Flat),
            _ => None,
        };
        note
    };
    let mut chord = Chord::single(
        Pitch::new(pitches[0].0, pitches[0].1, pitches[0].2),
        Duration::new(value),
    );
    chord.notes = pitches.iter().map(note).collect();
    chord.articulations = marks.to_vec();
    Event::Chord(chord)
}

fn chord_mut(event: &mut Event) -> &mut Chord {
    match event {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("a chord was expected"),
    }
}

fn with(mut event: Event, change: impl FnOnce(&mut Chord)) -> Event {
    change(chord_mut(&mut event));
    event
}

/// Every curve on notes with stems either way, then what they stand beside:
/// seconds, dots, flags, beams, accidentals, ledger lines, graces, an
/// arpeggio, breath marks, two voices, ties and slurs.
fn slides_score() -> Score {
    use NoteValue::{Eighth, Half, Quarter, Sixteenth};
    let one = |step, alter, octave, value, marks: &[Articulation]| {
        slid(value, &[(step, alter, octave)], marks)
    };
    let pairs: Vec<Event> = SLIDES
        .iter()
        .flat_map(|&mark| {
            [(Step::F, 4), (Step::E, 5)]
                .map(|(step, octave)| one(step, 0, octave, Quarter, &[mark]))
        })
        .collect();
    let mut bars: Vec<Vec<Event>> = pairs.chunks(4).map(<[Event]>::to_vec).collect();

    let dotted = |event| {
        with(event, |chord| {
            chord.duration = Duration::dotted(Quarter, 1);
        })
    };
    bars.push(vec![
        slid(
            Quarter,
            &[(Step::C, 0, 4), (Step::D, 0, 4), (Step::E, 0, 4)],
            &[SCOOP, DOIT],
        ),
        dotted(slid(
            Quarter,
            &[(Step::A, 0, 4), (Step::B, 0, 4)],
            &[PLOP, FALL],
        )),
        one(Step::C, 1, 5, Eighth, &[SCOOP]),
        one(Step::F, 0, 4, Eighth, &[FALL]),
        one(Step::A, 0, 5, Eighth, &[SCOOP, FALL]),
    ]);
    bars.push(
        [
            (Step::F, 1, 4, [SCOOP].as_slice()),
            (Step::G, 1, 4, &[DOIT]),
            (Step::A, -1, 4, &[FALL]),
            (Step::B, -1, 4, &[PLOP]),
            (Step::C, 0, 5, &[FALL]),
            (Step::B, 0, 4, &[SCOOP]),
            (Step::C, 1, 5, &[DOIT]),
            (Step::D, 0, 5, &[PLOP]),
            (Step::A, 0, 3, &[FALL]),
            (Step::B, 0, 3, &[SCOOP]),
            (Step::C, 0, 4, &[DOIT]),
            (Step::D, 0, 4, &[PLOP]),
            (Step::E, 0, 5, &[LONG_FALL]),
            (Step::F, 1, 5, &[]),
            (Step::G, 0, 5, &[DOIT]),
            (Step::A, -1, 5, &[SCOOP]),
        ]
        .map(|(step, alter, octave, marks)| one(step, alter, octave, Sixteenth, marks))
        .to_vec(),
    );
    let graced = |event, pitches: &[Step]| {
        with(event, |chord| {
            chord.graces = pitches
                .iter()
                .map(|&step| Grace::single(Pitch::new(step, 0, 5), NoteValue::Eighth))
                .collect();
        })
    };
    let breath = Articulation::BreathMark(BreathShape::Comma);
    let caesura = Articulation::Caesura(CaesuraShape::Normal);
    bars.push(vec![
        graced(one(Step::F, 0, 5, Quarter, &[SCOOP]), &[Step::D, Step::E]),
        with(
            slid(
                Quarter,
                &[(Step::C, 1, 4), (Step::E, 0, 4), (Step::G, 0, 4)],
                &[SCOOP],
            ),
            |chord| chord.arpeggio = Some(Arpeggio::Rolled { direction: None }),
        ),
        one(Step::D, 0, 5, Quarter, &[FALL, breath]),
        one(Step::B, 0, 4, Quarter, &[DOIT, caesura]),
    ]);
    bars.push(vec![
        graced(one(Step::C, 0, 5, Quarter, &[SCOOP]), &[Step::D]),
        graced(one(Step::E, 0, 4, Quarter, &[PLOP]), &[Step::F]),
        one(Step::C, 0, 5, Half, &[LONG_FALL]),
    ]);
    bars.push(vec![
        one(Step::C, 0, 5, Quarter, &[FALL]),
        one(Step::C, 0, 5, Quarter, &[]),
        one(Step::E, 0, 4, Quarter, &[FALL]),
        one(Step::E, 0, 4, Quarter, &[]),
    ]);
    bars.push(vec![
        one(Step::G, 0, 4, Quarter, &[]),
        one(Step::C, 0, 4, Quarter, &[SCOOP]),
        one(Step::C, 0, 4, Quarter, &[FALL]),
        one(Step::G, 0, 4, Quarter, &[]),
    ]);
    let slurred = bars.len() - 1;
    let tied = slurred - 1;
    let mut score = slide_bars(bars);

    let voice = |number: u8, pitches: [(Step, i8, i8); 4]| {
        let mut voice = Voice::new(number);
        voice.events = pitches
            .into_iter()
            .zip([[SCOOP, FALL], [PLOP, DOIT], [SCOOP, FALL], [PLOP, DOIT]])
            .map(|(pitch, marks)| slid(Quarter, &[pitch], &marks))
            .collect();
        voice
    };
    let mut two_voices = Measure::new(score.parts[0].staves[0].measures.len() as u32 + 1);
    two_voices.voices = vec![
        voice(
            1,
            [
                (Step::D, 0, 5),
                (Step::C, 0, 5),
                (Step::A, 0, 4),
                (Step::D, 0, 5),
            ],
        ),
        voice(
            2,
            [
                (Step::B, 0, 4),
                (Step::A, 1, 4),
                (Step::E, 0, 4),
                (Step::F, 1, 4),
            ],
        ),
    ];
    two_voices.right_barline = Barline::Final;
    let measures = &mut score.parts[0].staves[0].measures;
    measures[slurred].right_barline = Barline::Regular;
    measures.push(two_voices);
    score.assign_ids();

    for (from, to) in [(0, 1), (2, 3)] {
        span(
            &mut score,
            SpannerKind::Tie,
            (0, tied, 0, from),
            (0, tied, 0, to),
        );
        span(
            &mut score,
            SpannerKind::Slur,
            (0, slurred, 0, from),
            (0, slurred, 0, to),
        );
    }
    score
}

/// The layout of one system of `score` at its natural width.
fn slide_layout(score: &Score, font: &SmuflFont) -> Layout {
    let mut options = options();
    options.system.justify_last = false;
    engrave(score, font, &NominalText, &options)
}

/// Every mark of the first staff, its curves included.
fn staff_marks(layout: &Layout) -> Vec<&Mark> {
    layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| {
            let staff = &system.staves[0];
            staff
                .marks
                .iter()
                .chain(staff.measures.iter().flat_map(|measure| &measure.marks))
        })
        .collect()
}

/// The ink of the curve drawn for `mark` on the chord at event `event` of the
/// first bar.
fn slide_ink(
    layout: &Layout,
    score: &Score,
    metrics: &Metrics,
    event: usize,
    mark: Articulation,
) -> Rect {
    let chord = chord_at(score, 0, 0, 0, event);
    let index = chord
        .articulations
        .iter()
        .position(|&held| held == mark)
        .expect("the chord holds the mark");
    let staff = &layout.pages[0].systems[0].staves[0];
    let drawn = articulation_mark(staff, chord.id, index);
    assert_eq!(drawn.role(), MarkRole::Slide);
    bounds(drawn, metrics)
}

/// The box of all the marks of `role` sourced by `id`.
fn ink_of(layout: &Layout, metrics: &Metrics, role: MarkRole, id: Id) -> Rect {
    let found = staff_marks(layout)
        .into_iter()
        .filter(|mark| mark.role() == role && mark.source.is_some_and(|source| source.id == id))
        .map(|mark| bounds(mark, metrics))
        .reduce(|a, b| {
            Rect::new(
                a.left.min(b.left),
                a.top.min(b.top),
                a.right.max(b.right),
                a.bottom.max(b.bottom),
            )
        });
    found.unwrap_or_else(|| panic!("no {role:?} of {}", id.number()))
}

/// A curve beside a note as points along it: a quarter of an ellipse across its
/// box, which is near the shape of all eight.
fn slide_points(glyph: &str, ink: Rect) -> Vec<Point> {
    let rises = glyph == "brassScoop" || glyph.starts_with("brassDoit");
    (0..=40)
        .map(|step| {
            let angle = std::f32::consts::FRAC_PI_2 * step as f32 / 40.0;
            let y = if rises {
                ink.top + ink.height() * angle.cos()
            } else {
                ink.bottom - ink.height() * angle.cos()
            };
            Point::new(ink.left + ink.width() * angle.sin(), y)
        })
        .collect()
}

/// The points of a drawn tie, slur or glissando.
fn curve_points(mark: &Mark) -> Vec<Point> {
    let along = |from: Point, to: Point| {
        (0..=100).map(move |step| {
            let t = step as f32 / 100.0;
            Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
        })
    };
    match &mark.kind {
        MarkKind::Line(line) if line.role == MarkRole::Glissando => {
            along(line.from, line.to).collect()
        }
        MarkKind::Path(shape) => {
            let mut points = Vec::new();
            let mut from = Point::new(0.0, 0.0);
            for command in &shape.path.commands {
                match *command {
                    PathCommand::MoveTo(to) => from = to,
                    PathCommand::CubicTo {
                        control1,
                        control2,
                        to,
                    } => {
                        for step in 0..=200 {
                            let t = step as f32 / 200.0;
                            let u = 1.0 - t;
                            let at = |a: f32, b: f32, c: f32, d: f32| {
                                u * u * u * a
                                    + 3.0 * u * u * t * b
                                    + 3.0 * u * t * t * c
                                    + t * t * t * d
                            };
                            points.push(Point::new(
                                at(from.x, control1.x, control2.x, to.x),
                                at(from.y, control1.y, control2.y, to.y),
                            ));
                        }
                        from = to;
                    }
                    PathCommand::LineTo(to) => {
                        points.extend(along(from, to));
                        from = to;
                    }
                    _ => {}
                }
            }
            points
        }
        _ => Vec::new(),
    }
}

/// Asserts that no curve beside a note touches another glyph, a stem, a beam,
/// a ledger line or a barline, and that no tie, slur or glissando runs into
/// one.
fn assert_slides_are_clear(layout: &Layout, metrics: &Metrics) -> usize {
    let marks = staff_marks(layout);
    let barlines: Vec<&Mark> = layout
        .pages
        .iter()
        .flat_map(|page| &page.systems)
        .flat_map(|system| &system.marks)
        .filter(|mark| mark.role() == MarkRole::Barline)
        .collect();
    let mut slides = 0;
    for slide in &marks {
        let MarkKind::Glyph(glyph) = &slide.kind else {
            continue;
        };
        if glyph.role != MarkRole::Slide {
            continue;
        }
        slides += 1;
        let ink = bounds(slide, metrics);
        for other in marks.iter().chain(&barlines) {
            if std::ptr::eq(*other, *slide) || other.role() == MarkRole::StaffLine {
                continue;
            }
            if matches!(other.kind, MarkKind::Path(_)) || other.role() == MarkRole::Glissando {
                let points = slide_points(glyph.glyph, ink);
                for drawn in curve_points(other) {
                    for point in &points {
                        assert!(
                            (drawn.x - point.x).hypot(drawn.y - point.y) > 0.08,
                            "{} of {:?} runs into {:?} at {point:?}",
                            glyph.glyph,
                            slide.source,
                            other.role(),
                        );
                    }
                }
                continue;
            }
            // Curves of two voices run side by side.
            if other.role() == MarkRole::Slide {
                continue;
            }
            let rect = bounds(other, metrics);
            assert!(
                rect.right <= ink.left + 1e-3
                    || rect.left >= ink.right - 1e-3
                    || rect.bottom <= ink.top + 1e-3
                    || rect.top >= ink.bottom - 1e-3,
                "{} of {:?} at {ink:?} touches {:?} at {rect:?}",
                glyph.glyph,
                slide.source,
                other.role(),
            );
        }
    }
    slides
}

#[test]
fn every_slide_glyph_is_in_the_font() {
    let font = font_or_skip!();
    for mark in SLIDES {
        let name = mark.glyph_name(true);
        assert_eq!(name, mark.glyph_name(false));
        assert!(font.glyph_id(name).is_ok(), "{name} is not in the font");
    }
}

#[test]
fn slides_engrave_as_expected() {
    let font = font_or_skip!();
    check("slides", &slides_score(), &font);
}

#[test]
fn slides_touch_no_other_ink() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = slides_score();
    let held: usize = score.parts[0].staves[0]
        .measures
        .iter()
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .map(|event| match event {
            Event::Chord(chord) => chord
                .articulations
                .iter()
                .filter(|mark| mark.is_slide())
                .count(),
            Event::Rest(_) => 0,
        })
        .sum();
    // Justified, and at its natural width, which is the tighter of the two.
    for justify in [true, false] {
        let mut options = options();
        options.system.justify_last = justify;
        let layout = engrave(&score, &font, &NominalText, &options);
        assert_eq!(assert_slides_are_clear(&layout, &metrics), held);
    }
}

#[test]
fn slide_in_stands_left_of_the_accidental_and_right_of_graces() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = slide_bars(vec![vec![
        with(
            slid(NoteValue::Quarter, &[(Step::F, 1, 4)], &[SCOOP]),
            |chord| {
                chord.graces = vec![Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth)];
            },
        ),
        with(
            slid(
                NoteValue::Quarter,
                &[(Step::C, 1, 5), (Step::E, 0, 5)],
                &[PLOP],
            ),
            |chord| chord.arpeggio = Some(Arpeggio::Rolled { direction: None }),
        ),
    ]]);
    let layout = slide_layout(&score, &font);

    let first = chord_at(&score, 0, 0, 0, 0);
    let scoop = slide_ink(&layout, &score, &metrics, 0, SCOOP);
    let sign = ink_of(&layout, &metrics, MarkRole::Accidental, first.notes[0].id);
    let grace = ink_of(
        &layout,
        &metrics,
        MarkRole::Notehead,
        first.graces[0].notes[0].id,
    );
    assert!(scoop.right < sign.left, "{scoop:?} {sign:?}");
    assert!(scoop.left > grace.right, "{scoop:?} {grace:?}");

    let second = chord_at(&score, 0, 0, 0, 1);
    let plop = slide_ink(&layout, &score, &metrics, 1, PLOP);
    let roll = ink_of(&layout, &metrics, MarkRole::Arpeggio, second.id);
    assert!(plop.right < roll.left, "{plop:?} {roll:?}");
    // Level with the highest note of the chord, which it leads into.
    let top = ink_of(&layout, &metrics, MarkRole::Notehead, second.notes[1].id);
    let middle = (top.top + top.bottom) * 0.5;
    assert!((plop.bottom - middle).abs() < 0.1, "{plop:?} {top:?}");
}

#[test]
fn slide_out_clears_dots_and_a_flag() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = slide_bars(vec![vec![
        with(
            slid(NoteValue::Quarter, &[(Step::A, 0, 4)], &[FALL]),
            |chord| chord.duration = Duration::dotted(NoteValue::Quarter, 2),
        ),
        slid(NoteValue::Eighth, &[(Step::F, 0, 4)], &[DOIT]),
        // On a ledger line, which reaches past the head at the curve's height.
        slid(NoteValue::Quarter, &[(Step::C, 0, 4)], &[FALL]),
    ]]);
    let layout = slide_layout(&score, &font);

    for (event, mark, role) in [
        (0, FALL, MarkRole::AugmentationDot),
        (1, DOIT, MarkRole::Flag),
    ] {
        let chord = chord_at(&score, 0, 0, 0, event);
        let id = match role {
            MarkRole::Flag => chord.id,
            _ => chord.notes[0].id,
        };
        let ink = slide_ink(&layout, &score, &metrics, event, mark);
        let other = ink_of(&layout, &metrics, role, id);
        assert!(ink.left > other.right, "{ink:?} {other:?}");
    }
    let ledger = ink_of(
        &layout,
        &metrics,
        MarkRole::LedgerLine,
        chord_at(&score, 0, 0, 0, 2).id,
    );
    let ink = slide_ink(&layout, &score, &metrics, 2, FALL);
    assert!(ink.left > ledger.right, "{ink:?} {ledger:?}");
}

#[test]
fn slide_out_keeps_clear_of_the_next_accidental_in_tight_spacing() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let sixteenths: Vec<Event> = (0..16)
        .map(|index| {
            let marks: &[Articulation] = if index == 4 { &[LONG_FALL] } else { &[] };
            slid(NoteValue::Sixteenth, &[(Step::C, 1, 5)], marks)
        })
        .collect();
    let score = slide_bars(vec![sixteenths.clone(), sixteenths]);
    let mut options = options();
    options.spacing.rule = SpacingRule::InterOnset;
    options.system.justify_last = false;
    let layout = engrave(&score, &font, &NominalText, &options);

    let fall = slide_ink(&layout, &score, &metrics, 4, LONG_FALL);
    let next = chord_at(&score, 0, 0, 0, 5);
    let sign = ink_of(&layout, &metrics, MarkRole::Accidental, next.notes[0].id);
    assert!(fall.right < sign.left, "{fall:?} {sign:?}");
}

#[test]
fn slide_out_comes_before_a_breath_mark() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for mark in [
        Articulation::BreathMark(BreathShape::Comma),
        Articulation::Caesura(CaesuraShape::Normal),
    ] {
        let score = slide_bars(vec![vec![
            slid(NoteValue::Quarter, &[(Step::D, 0, 5)], &[DOIT, mark]),
            slid(NoteValue::Quarter, &[(Step::C, 1, 5)], &[]),
        ]]);
        let layout = slide_layout(&score, &font);
        let doit = slide_ink(&layout, &score, &metrics, 0, DOIT);
        let chord = chord_at(&score, 0, 0, 0, 0);
        let after = ink_of(&layout, &metrics, MarkRole::BreathMark, chord.id);
        assert!(after.left > doit.right, "{after:?} {doit:?}");
        let next = chord_at(&score, 0, 0, 0, 1);
        let sign = ink_of(&layout, &metrics, MarkRole::Accidental, next.notes[0].id);
        assert!(after.right < sign.left, "{after:?} {sign:?}");
    }
}

#[test]
fn slide_out_on_the_last_note_stands_before_the_barline() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let quarters = |marks: &[Articulation]| {
        [&[], &[], &[], marks]
            .map(|marks| slid(NoteValue::Quarter, &[(Step::D, 0, 5)], marks))
            .to_vec()
    };
    let score = slide_bars(vec![quarters(&[LONG_FALL]), quarters(&[])]);
    let layout = slide_layout(&score, &font);
    let fall = slide_ink(&layout, &score, &metrics, 3, LONG_FALL);
    let barline = layout.pages[0].systems[0]
        .marks
        .iter()
        .filter(|mark| mark.role() == MarkRole::Barline)
        .map(|mark| bounds(mark, &metrics))
        .filter(|rect| rect.right > fall.left)
        .map(|rect| rect.left)
        .fold(f32::MAX, f32::min);
    assert!(fall.right < barline, "{fall:?} {barline}");
}

#[test]
fn slide_in_stands_clear_of_the_clef_and_key() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let mut score = slide_bars(vec![vec![
        slid(NoteValue::Half, &[(Step::F, 0, 5)], &[SCOOP]),
        with(
            slid(NoteValue::Half, &[(Step::D, 0, 3)], &[PLOP]),
            |chord| chord.clef_change = Some(Clef::BASS),
        ),
    ]]);
    score.parts[0].staves[0].measures[0].attributes.key = Some(Key::Fifths(-3));
    let layout = slide_layout(&score, &font);

    let before = |ink: Rect, role: MarkRole| {
        staff_marks(&layout)
            .into_iter()
            .filter(|mark| mark.role() == role)
            .map(|mark| bounds(mark, &metrics).right)
            .filter(|&right| right < ink.right)
            .fold(f32::MIN, f32::max)
    };
    let scoop = slide_ink(&layout, &score, &metrics, 0, SCOOP);
    for role in [MarkRole::KeySignature, MarkRole::TimeSignature] {
        assert!(before(scoop, role) < scoop.left, "{role:?} {scoop:?}");
    }
    let plop = slide_ink(&layout, &score, &metrics, 1, PLOP);
    assert!(before(plop, MarkRole::Clef) < plop.left, "{plop:?}");
}

#[test]
fn slide_of_one_voice_clears_the_other() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // The other voice's sign stands left of its own head, and its dot right of
    // it, where this voice alone would put its curves.
    let mut score = slide_bars(vec![vec![
        slid(NoteValue::Quarter, &[(Step::G, 0, 4)], &[]),
        slid(NoteValue::Quarter, &[(Step::C, 0, 5)], &[SCOOP, DOIT]),
    ]]);
    let mut lower = Voice::new(2);
    lower.events = vec![
        slid(NoteValue::Quarter, &[(Step::E, 0, 4)], &[]),
        with(slid(NoteValue::Quarter, &[(Step::A, 1, 4)], &[]), |chord| {
            chord.duration = Duration::dotted(NoteValue::Quarter, 1)
        }),
    ];
    score.parts[0].staves[0].measures[0].voices.push(lower);
    score.assign_ids();
    let layout = slide_layout(&score, &font);

    let other = chord_at(&score, 0, 0, 1, 1);
    let scoop = slide_ink(&layout, &score, &metrics, 1, SCOOP);
    let sign = ink_of(&layout, &metrics, MarkRole::Accidental, other.notes[0].id);
    assert!(scoop.right < sign.left, "{scoop:?} {sign:?}");
    // The dot is level with the foot of nothing here but the doit's own note,
    // so the doit only has to stay off it.
    let doit = slide_ink(&layout, &score, &metrics, 1, DOIT);
    let dot = ink_of(
        &layout,
        &metrics,
        MarkRole::AugmentationDot,
        other.notes[0].id,
    );
    assert!(
        doit.left > dot.right || doit.bottom < dot.top,
        "{doit:?} {dot:?}"
    );
    assert_slides_are_clear(&layout, &metrics);
}

#[test]
fn slide_has_room_beyond_the_graces_of_the_other_voice() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // At the start of a bar there is nothing to give way: the plop would stand
    // on the time signature or the barline.
    let graced = || {
        vec![with(
            slid(NoteValue::Whole, &[(Step::E, 0, 5)], &[]),
            |chord| {
                let grace = |step| Grace::single(Pitch::new(step, 0, 5), NoteValue::Eighth);
                chord.graces = vec![grace(Step::C), grace(Step::D)];
            },
        )]
    };
    let mut score = slide_bars(vec![graced(), graced()]);
    for measure in &mut score.parts[0].staves[0].measures {
        let mut lower = Voice::new(2);
        lower.events = vec![slid(NoteValue::Whole, &[(Step::A, 0, 4)], &[PLOP])];
        measure.voices.push(lower);
    }
    score.assign_ids();
    let layout = slide_layout(&score, &font);
    assert_eq!(assert_slides_are_clear(&layout, &metrics), 2);
}

/// The ends of the slurs of the first staff, each against the middle of the
/// notehead it belongs to, which is what spacing moves it with.
fn slur_ends_by_their_notes(layout: &Layout, score: &Score, metrics: &Metrics) -> Vec<(f32, f32)> {
    let slurs: Vec<&Mark> = staff_marks(layout)
        .into_iter()
        .filter(|mark| mark.role() == MarkRole::Slur)
        .collect();
    slurs
        .iter()
        .zip(&score.parts[0].spanners)
        .flat_map(|(slur, spanner)| {
            let points = curve_points(slur);
            // The first and the furthest point are the two ends.
            let from = points[0];
            let to = points
                .iter()
                .copied()
                .fold(from, |to, point| if point.x > to.x { point } else { to });
            [(from, spanner.from), (to, spanner.to)].map(|(end, chord)| {
                let note = score.parts[0].staves[0]
                    .measures
                    .iter()
                    .flat_map(|measure| &measure.voices)
                    .flat_map(|voice| &voice.events)
                    .find_map(|event| match event {
                        Event::Chord(held) if held.id == chord => Some(held.notes[0].id),
                        _ => None,
                    })
                    .expect("a slur ends on a chord");
                let head = ink_of(layout, metrics, MarkRole::Notehead, note);
                (end.x - (head.left + head.right) * 0.5, end.y - head.top)
            })
        })
        .collect()
}

/// Four quarters on `steps` in `octave` under one slur, with `first` and `last`
/// on the notes it starts and ends on.
fn slurred_phrase(
    steps: [Step; 4],
    octave: i8,
    first: Option<Articulation>,
    last: Option<Articulation>,
) -> Score {
    let events = steps
        .into_iter()
        .enumerate()
        .map(|(index, step)| {
            let mark = match index {
                0 => first,
                3 => last,
                _ => None,
            };
            let marks: Vec<Articulation> = mark.into_iter().collect();
            slid(NoteValue::Quarter, &[(step, 0, octave)], &marks)
        })
        .collect();
    let mut score = slide_bars(vec![events]);
    span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 3));
    score
}

/// The ends of the slurs of `score`, against their notes.
fn slur_ends_of(score: &Score, font: &SmuflFont) -> Vec<(f32, f32)> {
    let metrics = Metrics::new(font, &NominalText);
    slur_ends_by_their_notes(&slide_layout(score, font), score, &metrics)
}

#[test]
fn slide_does_not_move_a_slur() {
    use Step::{C, D, E, F};
    let font = font_or_skip!();
    // Slurs that go clear of the curves: on the other side of the notes from
    // them, or on the same side with each curve on the far side of its note.
    for (steps, octave, first, last) in [
        ([C, D, E, F], 5, Some(FALL), Some(SCOOP)),
        ([C, D, E, F], 4, Some(DOIT), Some(PLOP)),
        ([C, D, E, F], 4, Some(SCOOP), Some(FALL)),
        ([F, E, D, C], 5, Some(PLOP), Some(DOIT)),
    ] {
        let plain = slur_ends_of(&slurred_phrase(steps, octave, None, None), &font);
        let slid = slur_ends_of(&slurred_phrase(steps, octave, first, last), &font);
        for (plain, slid) in plain.iter().zip(slid) {
            assert!(
                (plain.0 - slid.0).abs() < 1e-3 && (plain.1 - slid.1).abs() < 1e-3,
                "{first:?} {last:?} at {octave}: {plain:?} {slid:?}"
            );
        }
    }
}

#[test]
fn slide_is_passed_by_a_slur_that_would_cross_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // Short slurs over wide intervals, which run through where a curve stands
    // at either end, and longer ones through a curve on the note between.
    for (steps, to, marked, mark) in [
        ([Step::G, Step::C, Step::B], 1, 1, SCOOP),
        ([Step::C, Step::G, Step::B], 1, 0, FALL),
        ([Step::C, Step::D, Step::E], 2, 1, SCOOP),
        ([Step::G, Step::A, Step::B], 2, 1, LONG_FALL),
    ] {
        let phrase = |mark: Option<Articulation>| {
            let events = steps
                .into_iter()
                .enumerate()
                .map(|(index, step)| {
                    let marks: Vec<Articulation> =
                        mark.filter(|_| index == marked).into_iter().collect();
                    slid(NoteValue::Eighth, &[(step, 0, 4)], &marks)
                })
                .collect();
            let mut score = slide_bars(vec![events]);
            span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, to));
            score
        };
        let score = phrase(Some(mark));
        let layout = slide_layout(&score, &font);
        assert_eq!(assert_slides_are_clear(&layout, &metrics), 1);
        // It still reaches its notes.
        let plain = slur_ends_of(&phrase(None), &font);
        for (plain, slid) in plain.iter().zip(slur_ends_of(&score, &font)) {
            assert!(
                (plain.0 - slid.0).abs() < 0.1,
                "{mark:?}: {plain:?} {slid:?}"
            );
        }
    }
}

#[test]
fn slide_in_is_cleared_by_the_slur_of_the_graces() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    // Under the notes with the grace above or below, and over the stems.
    for (grace, note, mark) in [
        ((Step::D, 5), (Step::C, 5), SCOOP),
        ((Step::D, 4), (Step::C, 5), SCOOP),
        ((Step::C, 4), (Step::E, 4), SCOOP),
        ((Step::G, 5), (Step::C, 5), PLOP),
        ((Step::D, 5), (Step::F, 5), SCOOP),
        ((Step::B, 4), (Step::D, 5), PLOP),
    ] {
        let score = slide_bars(vec![vec![with(
            slid(NoteValue::Quarter, &[(note.0, 0, note.1)], &[mark]),
            |chord| {
                chord.graces = vec![Grace::single(
                    Pitch::new(grace.0, 0, grace.1),
                    NoteValue::Eighth,
                )];
            },
        )]]);
        let layout = slide_layout(&score, &font);
        let slurs = staff_marks(&layout)
            .into_iter()
            .filter(|mark| mark.role() == MarkRole::Slur)
            .count();
        assert_eq!(slurs, 1);
        assert_eq!(assert_slides_are_clear(&layout, &metrics), 1);
    }
}

#[test]
fn slide_moves_the_ends_of_a_tie_and_a_glissando_past_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let straight = SpannerKind::Glissando {
        line: GlissandoLine::Straight,
    };
    for kind in [SpannerKind::Tie, straight] {
        for (step, out, into) in [(Step::C, FALL, SCOOP), (Step::C, DOIT, PLOP)] {
            for (octave, on_first) in [(4, true), (4, false), (5, true), (5, false)] {
                let events = [on_first, !on_first]
                    .into_iter()
                    .zip([out, into])
                    .map(|(marked, mark)| {
                        let marks: &[Articulation] = match marked {
                            true => std::slice::from_ref(&mark),
                            false => &[],
                        };
                        slid(NoteValue::Half, &[(step, 0, octave)], marks)
                    })
                    .collect();
                let mut score = slide_bars(vec![events]);
                span(&mut score, kind, (0, 0, 0, 0), (0, 0, 0, 1));
                let layout = slide_layout(&score, &font);
                assert_eq!(assert_slides_are_clear(&layout, &metrics), 1);
                let lines = staff_marks(&layout)
                    .into_iter()
                    .filter(|mark| matches!(mark.role(), MarkRole::Tie | MarkRole::Glissando))
                    .count();
                assert_eq!(lines, 1, "{kind:?} {out:?} {into:?} {octave} {on_first}");
            }
        }
    }
}

#[test]
fn slide_is_picked_as_its_own_mark() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    let score = slide_bars(vec![vec![slid(
        NoteValue::Quarter,
        &[(Step::D, 0, 5)],
        &[Articulation::Accent, SCOOP, FALL],
    )]]);
    let layout = slide_layout(&score, &font);
    let chord = chord_at(&score, 0, 0, 0, 0).id;
    let found = targets(&layout.pages[0], &metrics);
    for (index, mark) in [(1, SCOOP), (2, FALL)] {
        let ink = slide_ink(&layout, &score, &metrics, 0, mark);
        let centre = Point::new((ink.left + ink.right) * 0.5, (ink.top + ink.bottom) * 0.5);
        let hit = at(&found, centre).expect("a click on a curve lands on it");
        assert_eq!(
            (hit.source, hit.role),
            (
                Source::attached(chord, Attached::Articulation, index),
                MarkRole::Slide
            )
        );
    }
}

/// Beam groups with their inner levels written as broken: sixteenths,
/// thirty-seconds broken from the second beam and from the third, a cue group,
/// stubs on either side of a break, and a group across two staves.
fn secondary_breaks_score() -> Score {
    use NoteValue::{Sixteenth, ThirtySecond};
    // Each group as its value, the steps, and for each note the written levels:
    // `b`egin, `c`ontinue, `e`nd.
    let group = |value: NoteValue, chords: &[(Step, &str)]| -> Vec<Event> {
        chords
            .iter()
            .map(|&(step, levels)| {
                let mut chord = Chord::single(Pitch::new(step, 0, 5), Duration::new(value));
                chord.beams = levels
                    .chars()
                    .map(|letter| match letter {
                        'b' => BeamAction::Begin,
                        'c' => BeamAction::Continue,
                        _ => BeamAction::End,
                    })
                    .collect();
                Event::Chord(chord)
            })
            .collect()
    };
    let thirty_seconds = |fourth: &'static str, fifth: &'static str| {
        use Step::{A, B, C, D, E, F, G};
        group(
            ThirtySecond,
            &[
                (C, "bbb"),
                (D, "ccc"),
                (E, "ccc"),
                (F, fourth),
                (G, fifth),
                (A, "ccc"),
                (B, "ccc"),
                (A, "eee"),
            ],
        )
    };
    let sixteenths = group(
        Sixteenth,
        &[
            (Step::C, "bb"),
            (Step::D, "ce"),
            (Step::E, "cb"),
            (Step::F, "ee"),
        ],
    );

    let mut first = Voice::new(1);
    first.events.extend(sixteenths.clone());
    first.events.extend(thirty_seconds("cee", "cbb"));
    first.events.extend(thirty_seconds("cce", "ccb"));
    let mut cue = sixteenths;
    for event in &mut cue {
        if let Event::Chord(chord) = event {
            chord.cue = true;
        }
    }
    first.events.extend(cue);

    // Stubs: one before the second note and one after the third.
    let mut second = Voice::new(1);
    second.events.extend(group(
        Sixteenth,
        &[
            (Step::G, "be"),
            (Step::A, "cb"),
            (Step::B, "ce"),
            (Step::C, "eb"),
        ],
    ));
    let mut crossing = group(
        Sixteenth,
        &[
            (Step::C, "bb"),
            (Step::D, "ce"),
            (Step::E, "cb"),
            (Step::F, "ee"),
        ],
    );
    for (event, step) in crossing[2..].iter_mut().zip([Step::E, Step::F]) {
        if let Event::Chord(chord) = event {
            chord.staff_shift = 1;
            chord.notes = vec![Note::new(Pitch::new(step, 0, 3))];
        }
    }
    second.events.extend(crossing);

    let bar = |number: u32, clef: Clef, voice: Voice| {
        let mut measure = Measure::new(number);
        if number == 1 {
            measure.attributes.clef = Some(clef);
            measure.attributes.time = Some(TimeSignature::new(4, 4));
        } else {
            measure.attributes.time = Some(TimeSignature::new(2, 4));
            measure.right_barline = Barline::Final;
        }
        measure.voices.push(voice);
        measure
    };
    let silent = || {
        let mut voice = Voice::new(1);
        voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
        voice
    };
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![Part {
            source_id: "P1".into(),
            staves: vec![
                Staff::new(vec![
                    bar(1, Clef::TREBLE, first),
                    bar(2, Clef::TREBLE, second),
                ]),
                Staff::new(vec![
                    bar(1, Clef::BASS, silent()),
                    bar(2, Clef::BASS, silent()),
                ]),
            ],
            ..Part::default()
        }],
        ..Score::default()
    };
    score.assign_ids();
    score
}

#[test]
fn secondary_breaks_engrave_as_expected() {
    let font = font_or_skip!();
    let score = secondary_breaks_score();
    check("secondary_breaks", &score, &font);

    // The breaks part the inner beams and move nothing else: the same slopes,
    // stem lengths and spacing as the whole beams have.
    let mut whole = score.clone();
    for staff in &mut whole.parts[0].staves {
        for event in staff.measures.iter_mut().flat_map(|measure| {
            measure
                .voices
                .iter_mut()
                .flat_map(|voice| &mut voice.events)
        }) {
            if let Event::Chord(chord) = event {
                chord.beams.truncate(1);
            }
        }
    }
    let split = |score: &Score| -> (Vec<String>, Vec<String>) {
        dump(&engrave(score, &font, &NominalText, &options()))
            .lines()
            .map(str::to_owned)
            .partition(|line| line.trim_start().starts_with("path Beam"))
    };
    let ((broken_beams, broken_rest), (whole_beams, whole_rest)) = (split(&score), split(&whole));
    assert_eq!(broken_rest, whole_rest);
    // One beam more for each break at a level: six groups, one of them broken
    // at two levels and one in two places.
    assert_eq!(broken_beams.len(), whole_beams.len() + 8);
}

/// A quarter and a beamed eighth triplet on G4, the middle note of the triplet
/// given `mark`, with a slur from the quarter ending on it where `slur` says so.
fn marked_triplet_score(mark: impl Fn(&mut Chord), slur: bool) -> Score {
    let ratio = TupletRatio::new(3, 2);
    let mut events = vec![note(Step::B, 4, NoteValue::Quarter)];
    for index in 0..3 {
        let mut chord = Chord::single(
            Pitch::new(Step::G, 0, 4),
            Duration::new(NoteValue::Eighth).with_tuplet(ratio),
        );
        chord.beams = vec![match index {
            0 => BeamAction::Begin,
            1 => BeamAction::Continue,
            _ => BeamAction::End,
        }];
        chord.tuplet_start = index == 0;
        chord.tuplet_stop = index == 2;
        if index == 1 {
            mark(&mut chord);
        }
        events.push(Event::Chord(chord));
    }
    let mut score = Score {
        info: ScoreInfo::default(),
        parts: vec![part(vec![treble_measure(TimeSignature::new(2, 4), events)])],
        ..Score::default()
    };
    if slur {
        span(&mut score, SpannerKind::Slur, (0, 0, 0, 0), (0, 0, 0, 2));
    }
    score.assign_ids();
    score
}

/// The ink of the tuplet that starts on `first`.
fn tuplet_ink(staff: &StaffLayout, metrics: &Metrics, first: Id) -> Rect {
    marks_of(staff, MarkRole::Tuplet, first)
        .into_iter()
        .map(|mark| bounds(mark, metrics))
        .reduce(|a, b| {
            Rect::new(
                a.left.min(b.left),
                a.top.min(b.top),
                a.right.max(b.right),
                a.bottom.max(b.bottom),
            )
        })
        .expect("the tuplet draws nothing")
}

#[test]
fn a_tuplet_number_stands_outside_the_signs_over_its_notes() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    type Mark = fn(&mut Chord);
    let signs: [(MarkRole, Mark); 3] = [
        (MarkRole::Fermata, |chord| {
            chord.fermata = Some(Fermata::default())
        }),
        (MarkRole::Ornament, |chord| {
            chord.ornament = Some(Ornament::new(OrnamentKind::Trill))
        }),
        (MarkRole::Articulation, |chord| {
            chord.articulations = vec![Articulation::UpBow]
        }),
    ];
    for (role, mark) in signs {
        // A slur ending on the note pushes a fermata or a trill out, which
        // must not leave it beyond the number.
        for slur in [false, true] {
            let score = marked_triplet_score(mark, slur);
            let layout = engrave(&score, &font, &NominalText, &options());
            let staff = &layout.pages[0].systems[0].staves[0];
            let number = tuplet_ink(staff, &metrics, chord_at(&score, 0, 0, 0, 1).id);
            let sign = mark_of(staff, role, chord_at(&score, 0, 0, 0, 2).id);
            let sign = bounds(sign, &metrics);
            assert!(
                number.bottom <= sign.top,
                "{role:?}, slur {slur}: the number {number:?} is not outside {sign:?}"
            );
        }
    }
}

#[test]
fn a_tuplet_number_stands_outside_a_trill_line() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for slur in [false, true] {
        let mut score = marked_triplet_score(
            |chord| chord.ornament = Some(Ornament::new(OrnamentKind::Trill)),
            slur,
        );
        span(
            &mut score,
            SpannerKind::TrillLine,
            (0, 0, 0, 2),
            (0, 0, 0, 3),
        );
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let number = tuplet_ink(staff, &metrics, chord_at(&score, 0, 0, 0, 1).id);
        let middle = chord_at(&score, 0, 0, 0, 2).id;
        let line = score.parts[0].spanners.last().expect("the line").id;
        let under = std::iter::once(mark_of(staff, MarkRole::Ornament, middle))
            .chain(trill_marks(&layout, line));
        for mark in under {
            let ink = bounds(mark, &metrics);
            assert!(
                number.bottom <= ink.top || number.right <= ink.left || number.left >= ink.right,
                "slur {slur}: the number {number:?} is not outside {ink:?}"
            );
        }
    }
}

/// A bracket under the staff goes the other way past the signs under it.
#[test]
fn a_tuplet_bracket_under_the_staff_stands_outside_the_signs_under_it() {
    let font = font_or_skip!();
    let metrics = Metrics::new(&font, &NominalText);
    for slur in [false, true] {
        let mut score = tuplet_score();
        let events = &mut score.parts[0].staves[0].measures[0].voices[0].events;
        for (index, event) in events.iter_mut().enumerate().skip(3) {
            let Event::Chord(chord) = event else {
                continue;
            };
            chord.tuplet_style.placement = Some(Placement::Below);
            if index == 4 {
                chord.fermata = Some(Fermata {
                    placement: Some(Placement::Below),
                    ..Fermata::default()
                });
            }
        }
        if slur {
            span(&mut score, SpannerKind::Slur, (0, 0, 0, 3), (0, 0, 0, 4));
        }
        score.assign_ids();
        let layout = engrave(&score, &font, &NominalText, &options());
        let staff = &layout.pages[0].systems[0].staves[0];
        let bracket = tuplet_ink(staff, &metrics, chord_at(&score, 0, 0, 0, 3).id);
        let fermata = mark_of(staff, MarkRole::Fermata, chord_at(&score, 0, 0, 0, 4).id);
        let fermata = bounds(fermata, &metrics);
        assert!(
            bracket.top >= fermata.bottom,
            "slur {slur}: the bracket {bracket:?} is not outside {fermata:?}"
        );
    }
}
