//! A change of metre: how the music is divided again, what each moment keeps
//! and what one undo takes back.

use otofu_document::{Document, lint};
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Articulation, BarStyle, Barline, BeamAction, Beats, Break, BreathShape, Chord,
    Clef, ClefShape, Command, Direction, DirectionKind, Duration, EndingStop, Event, Fermata,
    FermataShape, Fingering, Grace, Hairpin, Id, InstrumentSwitch, Key, Lyric, LyricAlign, Measure,
    Note, NoteValue, Part, Pitch, Rest, Score, Spanner, SpannerKind, Staff, Step, Syllabic,
    TimeSignature, TimeSymbol, Transpose, TupletRatio, Voice,
};
use otofu_playback::{PPQ, bar_lengths, perform, played_order};
use otofu_session::{BarAt, BarEdit, BarRange, BarRefusal, Session, View};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! font_or_skip {
    () => {
        match font() {
            Some(font) => font,
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

fn value(value: NoteValue) -> Duration {
    Duration::new(value)
}

fn dotted(value: NoteValue) -> Duration {
    Duration::dotted(value, 1)
}

const WHOLE: NoteValue = NoteValue::Whole;
const HALF: NoteValue = NoteValue::Half;
const QUARTER: NoteValue = NoteValue::Quarter;
const EIGHTH: NoteValue = NoteValue::Eighth;

fn chord(steps: &[(Step, i8)], duration: Duration) -> Event {
    let mut chord = Chord::single(Pitch::new(steps[0].0, 0, steps[0].1), duration);
    chord.notes = steps
        .iter()
        .map(|&(step, octave)| Note::new(Pitch::new(step, 0, octave)))
        .collect();
    Event::Chord(chord)
}

fn c(duration: Duration) -> Event {
    chord(&[(Step::C, 5)], duration)
}

fn sharp(duration: Duration) -> Event {
    Event::Chord(Chord::single(Pitch::new(Step::F, 1, 4), duration))
}

fn rest(duration: Duration) -> Event {
    Event::Rest(Rest::new(duration))
}

fn spacer(duration: Duration) -> Event {
    Event::Rest(Rest::spacer(duration))
}

fn chord_of(event: &mut Event) -> &mut Chord {
    match event {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("a chord was expected"),
    }
}

fn voices(number: u32, held: Vec<(u8, Vec<Event>)>) -> Measure {
    let mut measure = Measure::new(number);
    for (number, events) in held {
        let mut voice = Voice::new(number);
        voice.events = events;
        measure.voices.push(voice);
    }
    measure
}

fn bar(number: u32, events: Vec<Event>) -> Measure {
    voices(number, vec![(1, events)])
}

/// One staff to a part, each stating 4/4 in C on its first bar and ending on a
/// final barline.
fn score(staves: Vec<Vec<Measure>>) -> Score {
    let mut score = Score {
        parts: staves
            .into_iter()
            .enumerate()
            .map(|(at, mut measures)| {
                measures[0].attributes.clef.get_or_insert(Clef::TREBLE);
                measures[0].attributes.key = Some(Key::C_MAJOR);
                measures[0]
                    .attributes
                    .time
                    .get_or_insert(TimeSignature::new(4, 4));
                if let Some(last) = measures.last_mut() {
                    last.right_barline = otofu_model::Barline::Final;
                }
                Part {
                    source_id: format!("P{}", at + 1),
                    staves: vec![Staff::new(measures)],
                    ..Part::default()
                }
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

fn open(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// Bars `first..=last` of the top staff.
fn range(first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part: 0,
        staff: 0,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

fn metre(beats: u8, unit: u8) -> TimeSignature {
    TimeSignature::new(beats, unit)
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// Changes the metre of bars `first..=last` and checks what every change has
/// to keep: one undo restores the score, a redo brings the change back, ids
/// are all named ahead and every bar keeps a place in the score's rules.
fn change(session: &mut Session, first: usize, last: usize, time: TimeSignature) -> BarEdit {
    let before = json(session);
    let edit = session
        .change_metre(&range(first, last), &time)
        .expect("the bars can be divided");
    if edit.commands.is_empty() {
        return edit;
    }
    for command in &edit.commands {
        if let Command::ReplaceMeasures { measures, .. } = command {
            for bar in measures.iter().flatten().flatten() {
                let events = bar.voices.iter().flat_map(|voice| &voice.events);
                assert!(bar.id.is_assigned());
                assert!(events.flat_map(Event::ids).all(Id::is_assigned));
            }
        }
    }
    session
        .apply(edit.commands.clone())
        .expect("the batch applies");
    assert_eq!(lint(session.score()), Vec::new());
    let after = json(session);
    session.undo().expect("one step undoes it");
    assert_eq!(json(session), before);
    session.redo().expect("and one redoes it");
    assert_eq!(json(session), after);
    edit
}

fn bars(session: &Session, part: usize) -> &[Measure] {
    &session.score().parts[part].staves[0].measures
}

fn events(bar: &Measure, number: u8) -> &[Event] {
    bar.voices
        .iter()
        .find(|voice| voice.number == number)
        .map_or(&[], |voice| &voice.events)
}

/// Each event of a voice as its duration, a rest marked.
fn written(bar: &Measure, number: u8) -> Vec<(Duration, bool)> {
    events(bar, number)
        .iter()
        .map(|event| (event.duration(), matches!(event, Event::Rest(_))))
        .collect()
}

fn note(duration: Duration) -> (Duration, bool) {
    (duration, false)
}

fn silence(duration: Duration) -> (Duration, bool) {
    (duration, true)
}

fn notes(event: &Event) -> &[Note] {
    match event {
        Event::Chord(chord) => &chord.notes,
        Event::Rest(_) => panic!("a chord was expected"),
    }
}

/// The curves of the first part, as kind and ends.
fn curves(session: &Session) -> Vec<(SpannerKind, Id, Id)> {
    session.score().parts[0]
        .spanners
        .iter()
        .map(|curve| (curve.kind, curve.from, curve.to))
        .collect()
}

/// Every note as it is played, with the moment it starts and its key.
fn starts(session: &Session) -> Vec<(Id, u64, String)> {
    let order: Vec<usize> = (0..session.score().measure_count()).collect();
    let mut starts: Vec<_> = perform(session.score(), &order)
        .notes
        .into_iter()
        .map(|note| (note.id, note.start, format!("{:?}", note.key)))
        .collect();
    starts.sort();
    starts
}

/// Every direction with the tick it stands at, in the order of the staves.
fn moments(session: &Session) -> Vec<(u64, String)> {
    let order: Vec<usize> = (0..session.score().measure_count()).collect();
    let played = perform(session.score(), &order).bars;
    let mut found = Vec::new();
    for staff in session.score().parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        for (measure, bar) in staff.measures.iter().zip(&played) {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            for voice in &measure.voices {
                let mut onset = Beats::default();
                for event in &voice.events {
                    for direction in event.directions() {
                        let at = onset + direction.offset;
                        let ticks = at * Beats::from_integer(4 * PPQ as i64);
                        found.push((
                            bar.start.saturating_add_signed(ticks.to_integer()),
                            format!("{:?}", direction.kind),
                        ));
                    }
                    onset += event.whole_notes(&time);
                }
            }
        }
    }
    found.sort();
    found
}

fn direction(kind: DirectionKind, offset: Beats) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

fn dynamic(text: &str, offset: Beats) -> Direction {
    direction(DirectionKind::Dynamic(text.to_owned()), offset)
}

#[test]
fn divide_splits_a_chord_into_tied_notes() {
    let mut fixture = score(vec![vec![
        bar(
            1,
            vec![
                c(value(QUARTER)),
                chord(&[(Step::E, 4), (Step::G, 4)], value(HALF)),
                c(value(QUARTER)),
            ],
        ),
        bar(2, vec![c(value(HALF)), c(value(HALF))]),
    ]]);
    let held = events(&fixture.parts[0].staves[0].measures[0], 1);
    let (lead, split) = (held[0].id(), held[1].clone());
    let (low, high) = (notes(&split)[0].id, notes(&split)[1].id);
    let tail = held[2].id();
    let lead_note = notes(&held[0])[0].id;
    // A slur and lines over the chord that splits, and curves leaving a note
    // of it.
    fixture.parts[0].spanners = vec![
        Spanner::new(SpannerKind::Slur, split.id(), tail),
        Spanner::new(SpannerKind::OctaveLine { octaves: 1 }, lead, split.id()),
        Spanner::new(SpannerKind::TrillLine, split.id(), split.id()),
        Spanner::new(
            SpannerKind::Glissando {
                line: otofu_model::GlissandoLine::Straight,
            },
            low,
            notes(&events(&fixture.parts[0].staves[0].measures[0], 1)[2])[0].id,
        ),
        Spanner::new(SpannerKind::Tie, lead_note, high),
    ];
    fixture.assign_ids();
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 0, 1, metre(2, 4));

    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 4);
    assert_eq!(
        written(&measures[0], 1),
        vec![note(value(QUARTER)), note(value(QUARTER))]
    );
    assert_eq!(
        written(&measures[1], 1),
        vec![note(value(QUARTER)), note(value(QUARTER))]
    );
    let first = &events(&measures[0], 1)[1];
    let second = &events(&measures[1], 1)[0];
    assert_eq!(first.id(), split.id());
    assert_eq!(notes(first)[0].id, low);
    assert_eq!(notes(first)[1].id, high);
    let pieces = notes(second);
    assert_eq!(
        curves(&session),
        vec![
            (SpannerKind::Slur, split.id(), tail),
            (SpannerKind::OctaveLine { octaves: 1 }, lead, second.id()),
            (SpannerKind::TrillLine, split.id(), second.id()),
            (
                SpannerKind::Glissando {
                    line: otofu_model::GlissandoLine::Straight
                },
                pieces[0].id,
                notes(&events(&measures[1], 1)[1])[0].id,
            ),
            (SpannerKind::Tie, lead_note, high),
            (SpannerKind::Tie, low, pieces[0].id),
            (SpannerKind::Tie, high, pieces[1].id),
        ]
    );
    assert_eq!(starts(&session), began);
}

#[test]
fn divide_keeps_marks_on_the_first_piece() {
    let mut marked = sharp(value(HALF));
    {
        let chord = chord_of(&mut marked);
        chord.notes[0].accidental = Some(Accidental::Sharp);
        chord.notes[0].fingering = Some(Fingering {
            text: "2".to_owned(),
            placement: None,
        });
        chord.articulations = vec![
            Articulation::Staccato,
            Articulation::BreathMark(BreathShape::Comma),
        ];
        chord.lyrics = vec![Lyric {
            number: 1,
            text: "la".to_owned(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        }];
        chord.graces = vec![Grace {
            id: Id::UNASSIGNED,
            notes: vec![Note::new(Pitch::new(Step::E, 0, 4))],
            value: EIGHTH,
            slash: true,
            staff_shift: 0,
        }];
        chord.fermata = Some(Fermata {
            shape: FermataShape::Normal,
            placement: None,
        });
        chord.directions = vec![dynamic("f", Beats::default())];
        chord.cue = true;
        chord.cue_sounds = true;
    }
    let mut beamed = [c(value(EIGHTH)), c(value(EIGHTH))];
    chord_of(&mut beamed[0]).beams = vec![BeamAction::Begin];
    chord_of(&mut beamed[1]).beams = vec![BeamAction::End];
    let [first, second] = beamed;
    let fixture = score(vec![vec![bar(
        1,
        vec![first, second, marked, c(value(QUARTER))],
    )]]);
    let before =
        chord_of(&mut events(&fixture.parts[0].staves[0].measures[0], 1)[2].clone()).clone();
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 0, 0, metre(2, 4));

    let measures = bars(&session, 0);
    let mut head = events(&measures[0], 1)[2].clone();
    let mut tail = events(&measures[1], 1)[0].clone();
    let (head, tail) = (chord_of(&mut head), chord_of(&mut tail));
    assert_eq!(head.duration, value(QUARTER));
    assert_eq!(head.id, before.id);
    assert_eq!(head.articulations, before.articulations[..1]);
    assert_eq!(head.lyrics, before.lyrics);
    assert_eq!(head.graces, before.graces);
    assert_eq!(head.directions, before.directions);
    assert_eq!(head.notes[0].accidental, Some(Accidental::Sharp));
    assert_eq!(head.notes[0].fingering, before.notes[0].fingering);
    assert_eq!(head.fermata, None);
    // A breath is taken where the note ends.
    assert_eq!(tail.articulations, before.articulations[1..]);
    assert!(tail.lyrics.is_empty() && tail.graces.is_empty());
    assert!(tail.directions.is_empty());
    assert_eq!(tail.notes[0].accidental, None);
    assert_eq!(tail.notes[0].fingering, None);
    assert_eq!(tail.fermata, before.fermata);
    assert!(tail.cue && tail.cue_sounds);
    assert!(
        measures
            .iter()
            .flat_map(|bar| events(bar, 1))
            .all(|event| matches!(event, Event::Chord(chord) if chord.beams.is_empty()))
    );
    // A split note starts when it did; its later piece is tied to the first.
    assert_eq!(starts(&session), began);
}

#[test]
fn divide_moves_directions_with_their_moment() {
    let mut long = c(value(WHOLE));
    chord_of(&mut long).directions = vec![
        dynamic("p", Beats::default()),
        direction(
            DirectionKind::HairpinStart {
                number: 1,
                shape: Hairpin::Crescendo,
            },
            Beats::new(1, 4),
        ),
        direction(DirectionKind::HairpinStop { number: 1 }, Beats::new(3, 4)),
    ];
    // Written on a note that stays in one piece, for moments past it, which a
    // new barline parts from it. What closes at that barline stays.
    let mut short = c(value(QUARTER));
    chord_of(&mut short).directions = vec![
        dynamic("f", Beats::new(1, 2)),
        direction(DirectionKind::PedalUp, Beats::new(1, 2)),
        dynamic("sf", Beats::new(3, 4)),
    ];
    // One that ends at the end of the bar it was in stays on its note.
    let mut last = c(value(QUARTER));
    chord_of(&mut last).directions = vec![direction(DirectionKind::PedalUp, Beats::new(1, 4))];
    let fixture = score(vec![vec![
        bar(1, vec![long]),
        bar(2, vec![short, c(value(QUARTER)), c(value(QUARTER)), last]),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let began = moments(&session);

    change(&mut session, 0, 0, metre(2, 4));

    assert_eq!(moments(&session), began);
    let measures = bars(&session, 0);
    let held = |bar: usize, event: usize| {
        events(&measures[bar], 1)[event]
            .directions()
            .iter()
            .map(|direction| direction.offset)
            .collect::<Vec<_>>()
    };
    let zero = Beats::default();
    assert_eq!(held(0, 0), vec![zero, Beats::new(1, 4)]);
    assert_eq!(held(1, 0), vec![Beats::new(1, 4)]);
    assert_eq!(held(2, 0), vec![Beats::new(1, 2)]);
    assert_eq!(held(3, 0), vec![zero]);
    assert_eq!(held(3, 1), vec![zero, Beats::new(1, 4)]);
}

#[test]
fn divide_keeps_a_clef_change_at_its_moment() {
    let quarters = |number| bar(number, (0..4).map(|_| c(value(QUARTER))).collect());
    let mut second = quarters(2);
    second.attributes.clef = Some(Clef::BASS);
    let mut third = quarters(3);
    *third.voices[0].events[2].clef_change_mut() = Some(Clef::ALTO);
    // A rest that only the clef keeps from being part of a longer silence, and
    // one that is all the staff has at its moment.
    let mut fourth = bar(4, vec![rest(value(HALF)), rest(value(HALF))]);
    *fourth.voices[0].events[1].clef_change_mut() = Some(Clef::TREBLE);
    let fixture = score(vec![vec![quarters(1), second, third, fourth, quarters(5)]]);
    let mut session = open(fixture, font_or_skip!());

    change(&mut session, 0, 0, metre(3, 4));

    let measures = bars(&session, 0);
    let stated: Vec<_> = measures
        .iter()
        .enumerate()
        .filter_map(|(at, bar)| Some((at, bar.attributes.clef?)))
        .collect();
    // The change of the third bar starts at beat 11, on the third beat of the
    // fourth new one.
    assert_eq!(stated, vec![(0, Clef::TREBLE)]);
    let inside: Vec<_> = measures
        .iter()
        .enumerate()
        .flat_map(|(at, bar)| {
            bar.clef_changes(&TimeSignature::new(3, 4))
                .into_iter()
                .map(move |(onset, clef)| (at, onset, clef))
        })
        .collect();
    assert_eq!(
        inside,
        vec![
            (1, Beats::new(1, 4), Clef::BASS),
            (3, Beats::new(1, 4), Clef::ALTO),
            (4, Beats::new(1, 2), Clef::TREBLE),
        ]
    );

    // At a new barline the change is the bar's own, which export keeps.
    change(&mut session, 0, 0, metre(2, 4));
    let measures = bars(&session, 0);
    assert_eq!(measures[2].attributes.clef, Some(Clef::BASS));
    assert_eq!(measures[5].attributes.clef, Some(Clef::ALTO));
    assert_eq!(events(&measures[5], 1)[0].clef_change(), None);
    assert_eq!(measures[7].attributes.clef, Some(Clef::TREBLE));
}

#[test]
fn divide_rewrites_signs_after_new_barlines() {
    let mut first = sharp(value(QUARTER));
    chord_of(&mut first).notes[0].accidental = Some(Accidental::Sharp);
    let fixture = score(vec![vec![
        bar(
            1,
            vec![
                first,
                sharp(value(QUARTER)),
                sharp(value(QUARTER)),
                sharp(value(QUARTER)),
            ],
        ),
        bar(2, vec![c(value(WHOLE))]),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let signs = |session: &Session| -> Vec<Vec<Option<Accidental>>> {
        bars(session, 0)
            .iter()
            .map(|bar| {
                events(bar, 1)
                    .iter()
                    .map(|event| notes(event)[0].accidental)
                    .collect()
            })
            .collect()
    };
    let sharp = Some(Accidental::Sharp);

    change(&mut session, 0, 0, metre(2, 4));
    assert_eq!(signs(&session)[0], vec![sharp, None]);
    assert_eq!(signs(&session)[1], vec![sharp, None]);

    // Back in one bar, the second sign is not needed any more.
    change(&mut session, 0, 0, metre(4, 4));
    assert_eq!(signs(&session)[0], vec![sharp, None, None, None]);

    // The later piece of a note with a sign is tied, and prints none.
    change(&mut session, 0, 0, metre(1, 8));
    assert_eq!(signs(&session)[0], vec![sharp]);
    assert_eq!(signs(&session)[1], vec![None]);
    assert_eq!(signs(&session)[2], vec![sharp]);
}

#[test]
fn divide_keeps_two_voices_apart() {
    let fixture = score(vec![vec![
        voices(1, vec![(1, vec![c(value(WHOLE))])]),
        // The second voice starts and ends inside the bar.
        voices(
            2,
            vec![
                (1, vec![c(value(WHOLE))]),
                (
                    2,
                    vec![spacer(value(QUARTER)), chord(&[(Step::E, 4)], value(HALF))],
                ),
            ],
        ),
        voices(3, vec![(1, vec![c(value(WHOLE))])]),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 0, 0, metre(3, 4));

    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 4);
    // Missing in the first old bar, so a spacer holds its place.
    assert_eq!(written(&measures[0], 2), vec![]);
    assert_eq!(
        written(&measures[1], 2),
        vec![
            silence(value(QUARTER)),
            silence(value(QUARTER)),
            note(value(QUARTER))
        ]
    );
    assert!(
        events(&measures[1], 2)[..2]
            .iter()
            .all(|event| { matches!(event, Event::Rest(rest) if !rest.visible) })
    );
    assert_eq!(written(&measures[2], 2), vec![note(value(QUARTER))]);
    assert_eq!(written(&measures[3], 2), vec![]);
    assert_eq!(starts(&session), began);
}

#[test]
fn divide_keeps_rests_that_say_something() {
    let fermata = Some(Fermata {
        shape: FermataShape::Long,
        placement: None,
    });
    let mut held = Rest::new(Duration::Measure);
    held.fermata = fermata;
    held.directions = vec![dynamic("p", Beats::new(3, 4))];
    let mut hidden = Rest::spacer(value(WHOLE));
    hidden.directions = vec![dynamic("f", Beats::default())];
    let fixture = score(vec![vec![
        voices(
            1,
            vec![
                (1, vec![c(value(WHOLE))]),
                (2, vec![Event::Rest(hidden.clone())]),
            ],
        ),
        voices(
            2,
            vec![
                (1, vec![Event::Rest(held)]),
                (2, vec![spacer(value(WHOLE))]),
            ],
        ),
        bar(3, vec![c(value(WHOLE))]),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let (began, marked) = (starts(&session), moments(&session));

    change(&mut session, 0, 0, metre(2, 4));

    assert_eq!(starts(&session), began);
    assert_eq!(moments(&session), marked);
    let measures = bars(&session, 0);
    // The hidden rest that carries a mark stays hidden; one that carries
    // nothing goes.
    assert!(matches!(
        &events(&measures[0], 2)[0],
        Event::Rest(rest) if !rest.visible && rest.directions == hidden.directions
    ));
    assert_eq!(written(&measures[2], 2), vec![]);
    let fermatas: Vec<_> = measures[2..4]
        .iter()
        .map(|bar| events(bar, 1)[0].fermata())
        .collect();
    assert_eq!(fermatas, vec![None, fermata]);
}

/// Playback leaves a lone whole-bar rest out of a bar's length, so a voice
/// that stops early must not be all that is left to measure it.
#[test]
fn divide_keeps_the_length_where_only_a_rest_reached_the_barline() {
    let fixture = score(vec![
        vec![
            bar(1, vec![c(value(QUARTER))]),
            bar(2, vec![c(value(WHOLE))]),
        ],
        vec![
            bar(1, vec![rest(value(HALF)), rest(value(HALF))]),
            bar(2, vec![c(value(WHOLE))]),
        ],
    ]);
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 0, 0, metre(2, 4));

    assert_eq!(starts(&session), began);
}

#[test]
fn divide_refuses_a_tuplet_across_a_barline() {
    let triplet = |start: bool, stop: bool| {
        let mut event = c(value(QUARTER).with_tuplet(TupletRatio::new(3, 2)));
        let chord = chord_of(&mut event);
        chord.tuplet_start = start;
        chord.tuplet_stop = stop;
        event
    };
    let fixture = score(vec![vec![
        bar(7, vec![c(value(WHOLE))]),
        bar(
            8,
            vec![
                c(value(QUARTER)),
                triplet(true, false),
                triplet(false, false),
                triplet(false, true),
                c(value(QUARTER)),
            ],
        ),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let before = json(&session);

    // From beat 5 to beat 7, which the barline of 6/4 would cut.
    assert_eq!(
        session.change_metre(&range(0, 0), &metre(6, 4)),
        Err(BarRefusal::Crosses { number: 8 })
    );
    assert_eq!(json(&session), before);

    // One that ends where a new bar does is kept whole.
    let held = written(&bars(&session, 0)[1], 1)[1..4].to_vec();
    change(&mut session, 0, 0, metre(7, 4));
    assert_eq!(written(&bars(&session, 0)[0], 1)[2..], held);
}

#[test]
fn free_time_keeps_the_bars_and_writes_the_beams_drawn() {
    let eighths = || (0..8).map(|_| c(value(EIGHTH))).collect();
    let fixture = score(vec![vec![bar(1, eighths()), bar(2, vec![c(value(WHOLE))])]]);
    let mut session = open(fixture, font_or_skip!());
    let held = written(&bars(&session, 0)[0], 1);

    change(&mut session, 0, 1, TimeSignature::Free);

    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 2);
    assert_eq!(measures[0].attributes.time, Some(TimeSignature::Free));
    assert_eq!(written(&measures[0], 1), held);
    let beams: Vec<_> = events(&measures[0], 1)
        .iter()
        .map(|event| match event {
            Event::Chord(chord) => chord.beams.clone(),
            Event::Rest(_) => Vec::new(),
        })
        .collect();
    let pair = [BeamAction::Begin, BeamAction::End].map(|beam| vec![beam]);
    assert_eq!(beams, vec![pair; 4].concat());
}

#[test]
fn free_time_and_back_gives_the_same_bars() {
    let fixture = score(vec![vec![
        bar(1, vec![c(value(HALF)), c(value(HALF))]),
        bar(2, vec![c(value(WHOLE))]),
    ]]);
    let mut session = open(fixture, font_or_skip!());
    let voices = |session: &Session| -> Vec<Vec<Voice>> {
        bars(session, 0)
            .iter()
            .map(|bar| bar.voices.clone())
            .collect()
    };
    let before = voices(&session);

    change(&mut session, 0, 0, TimeSignature::Free);
    change(&mut session, 0, 0, metre(4, 4));

    assert_eq!(voices(&session), before);
}

#[test]
fn divide_free_bars_as_one_stretch() {
    let quarters = |count| (0..count).map(|_| c(value(QUARTER))).collect();
    let mut first = bar(1, quarters(5));
    first.attributes.time = Some(TimeSignature::Free);
    let fixture = score(vec![vec![first, bar(2, quarters(3))]]);
    let mut session = open(fixture, font_or_skip!());

    change(&mut session, 0, 0, metre(4, 4));

    let measures = bars(&session, 0);
    let held: Vec<_> = measures.iter().map(|bar| written(bar, 1)).collect();
    let four = vec![note(value(QUARTER)); 4];
    assert_eq!(held, [four.clone(), four]);
}

#[test]
fn divide_takes_no_free_bar_for_a_pickup() {
    let three = || {
        let mut first = bar(1, (0..3).map(|_| c(value(QUARTER))).collect());
        first.number = 0;
        first.attributes.time = Some(TimeSignature::Free);
        score(vec![vec![first, bar(1, vec![c(value(WHOLE))])]])
    };
    let lengths = |time| {
        let mut session = open(three(), font().expect("checked below"));
        change(&mut session, 0, 0, time);
        bars(&session, 0)
            .iter()
            .map(|bar| (bar.number, written(bar, 1).len()))
            .collect::<Vec<_>>()
    };
    if font().is_none() {
        return;
    }

    // The three quarters and the whole note run on across the barlines.
    assert_eq!(lengths(metre(2, 4)), [(1, 2), (2, 2), (3, 1), (4, 2)]);
    // A bar of four is longer than the first, which would make that a pickup.
    assert_eq!(lengths(metre(4, 4)), [(1, 4), (2, 2)]);
}

#[test]
fn divide_fills_a_shorter_staff_of_a_free_bar() {
    let halves = |count| (0..count).map(|_| c(value(HALF))).collect();
    let mut first = [bar(1, halves(2)), bar(1, halves(1))];
    for bar in &mut first {
        bar.attributes.time = Some(TimeSignature::Free);
    }
    let [upper, lower] = first;
    let fixture = score(vec![vec![upper], vec![lower]]);
    let mut session = open(fixture, font_or_skip!());

    change(&mut session, 0, 0, metre(4, 4));

    assert_eq!(
        written(&bars(&session, 1)[0], 1),
        [note(value(HALF)), silence(value(HALF))]
    );
}

#[test]
fn the_bar_after_free_time_states_its_old_metre() {
    let whole = |number| bar(number, vec![c(value(WHOLE))]);
    let fixture = score(vec![vec![whole(1), whole(2), whole(3)]]);
    let mut session = open(fixture, font_or_skip!());

    change(&mut session, 0, 1, TimeSignature::Free);

    assert_eq!(bars(&session, 0)[2].attributes.time, Some(metre(4, 4)));
}

#[test]
fn divide_ties_a_note_over_a_group_start() {
    let fixture = score(vec![vec![bar(1, vec![c(value(WHOLE))])]]);
    let mut session = open(fixture, font_or_skip!());
    let five = TimeSignature::grouped(vec![3, 2], 8);

    change(&mut session, 0, 0, five);
    let bars = bars(&session, 0);
    assert_eq!(
        written(&bars[0], 1),
        [note(dotted(QUARTER)), note(value(QUARTER))]
    );
    assert_eq!(
        written(&bars[1], 1),
        [note(dotted(QUARTER)), silence(value(QUARTER))]
    );
    assert_eq!(curves(&session).len(), 2);
}

#[test]
fn a_metre_loses_its_groups_where_set_without_them() {
    let eighths = (0..5).map(|_| c(value(EIGHTH))).collect();
    let mut first = bar(1, eighths);
    first.attributes.time = Some(TimeSignature::grouped(vec![3, 2], 8));
    let mut session = open(score(vec![vec![first]]), font_or_skip!());
    let voices = bars(&session, 0)[0].voices.clone();

    change(&mut session, 0, 0, metre(5, 8));
    assert_eq!(bars(&session, 0)[0].attributes.time, Some(metre(5, 8)));
    assert_eq!(bars(&session, 0)[0].voices, voices);
}

#[test]
fn divide_with_equal_length_keeps_the_bars() {
    let mut beamed = [c(value(EIGHTH)), c(value(EIGHTH))];
    chord_of(&mut beamed[0]).beams = vec![BeamAction::Begin];
    chord_of(&mut beamed[1]).beams = vec![BeamAction::End];
    let [first, second] = beamed;
    let mut drums = bar(1, vec![c(value(WHOLE))]);
    drums.attributes.clef = Some(Clef {
        shape: ClefShape::Percussion,
        line: 3,
        octave_change: 0,
    });
    drums.attributes.time_hidden = true;
    let fixture = score(vec![
        vec![
            bar(1, vec![first, second, c(dotted(HALF))]),
            bar(2, vec![c(value(WHOLE))]),
        ],
        vec![drums, bar(2, vec![c(value(WHOLE))])],
    ]);
    let ids: Vec<Id> = fixture.parts[0].staves[0].measures[0].voices[0]
        .events
        .iter()
        .map(Event::id)
        .collect();
    let mut session = open(fixture, font_or_skip!());

    let edit = change(&mut session, 0, 0, metre(2, 2));

    assert_eq!(edit.select, Some(range(0, 0)));
    for part in 0..2 {
        let measures = bars(&session, part);
        assert_eq!(measures.len(), 2);
        assert_eq!(measures[0].attributes.time, Some(TimeSignature::new(2, 2)));
        assert!(!measures[0].attributes.time_hidden);
        assert_eq!(measures[1].attributes.time, None);
    }
    let held = events(&bars(&session, 0)[0], 1);
    assert_eq!(held.iter().map(Event::id).collect::<Vec<_>>(), ids);
    assert!(
        held.iter()
            .all(|event| matches!(event, Event::Chord(chord) if chord.beams.is_empty()))
    );
    // The same metre again changes nothing.
    let again = change(&mut session, 0, 0, metre(2, 2));
    assert_eq!((again.commands, again.select), (vec![], Some(range(0, 0))));
    let zero = change(&mut session, 0, 0, metre(0, 4));
    assert!(zero.commands.is_empty());
}

#[test]
fn divide_two_bars_only() {
    let whole = |number| bar(number, vec![c(value(WHOLE))]);
    // The numbers start again on the last bar.
    let mut fixture = score(vec![vec![
        whole(1),
        bar(2, vec![c(value(HALF)), rest(value(HALF))]),
        whole(3),
        whole(1),
    ]]);
    fixture.assign_ids();
    let kept = fixture.parts[0].staves[0].measures[2].voices.clone();
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    let edit = change(&mut session, 0, 1, metre(3, 4));

    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 5);
    // The last of the three is short, and holds written rests only, since a
    // whole-bar rest would last the metre.
    assert_eq!(written(&measures[2], 1), vec![silence(value(HALF))]);
    assert_eq!(measures[3].attributes.time, Some(TimeSignature::new(4, 4)));
    assert_eq!(measures[3].voices, kept);
    assert_eq!(
        measures.iter().map(|bar| bar.number).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 1]
    );
    assert_eq!(edit.select, Some(range(0, 2)));
    assert_eq!(starts(&session), began);
}

#[test]
fn divide_as_before_takes_the_change_off() {
    let whole = |number| bar(number, vec![c(value(WHOLE))]);
    let fixture = score(vec![
        vec![whole(1), whole(2), whole(3)],
        vec![whole(1), whole(2), whole(3)],
    ]);
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 1, 1, metre(3, 4));
    assert_eq!(
        bars(&session, 1)[1].attributes.time,
        Some(TimeSignature::new(3, 4))
    );
    change(&mut session, 1, 1, metre(4, 4));

    for part in 0..2 {
        let stated: Vec<_> = bars(&session, part)
            .iter()
            .map(|bar| bar.attributes.time.clone())
            .collect();
        assert_eq!(stated[0], Some(TimeSignature::new(4, 4)));
        assert!(stated[1..].iter().all(Option::is_none));
    }
    assert_eq!(starts(&session), began);
}

#[test]
fn divide_selects_the_first_new_bar() {
    let whole = |number| bar(number, vec![c(value(WHOLE))]);
    let fixture = score(vec![
        vec![whole(1), whole(2), whole(3)],
        vec![whole(1), whole(2), whole(3)],
    ]);
    let mut session = open(fixture, font_or_skip!());
    let lower = |measure| BarAt {
        part: 1,
        staff: 0,
        measure,
    };
    let one = BarRange::one(lower(1));

    let edit = session
        .change_metre(&one, &metre(2, 4))
        .expect("plain bars");
    assert_eq!(edit.select, Some(one));

    // Selected from the right, the corners stay the way round they were.
    let back = BarRange {
        from: lower(1),
        to: lower(0),
        stack: true,
    };
    let edit = session
        .change_metre(&back, &metre(2, 4))
        .expect("plain bars");
    assert_eq!(
        edit.select,
        Some(BarRange {
            from: lower(3),
            to: lower(0),
            stack: true,
        })
    );
    change(&mut session, 0, 1, metre(2, 4));
}

#[test]
fn divide_fills_the_last_bar_and_moves_the_final_barline() {
    let whole = |number| bar(number, vec![c(value(WHOLE))]);
    let mut closing = whole(2);
    closing.closing_clef = Some(Clef::BASS);
    let fixture = score(vec![vec![whole(1), closing]]);
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    change(&mut session, 0, 0, metre(3, 4));

    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 3);
    assert_eq!(
        written(&measures[2], 1),
        vec![note(value(HALF)), silence(value(QUARTER))]
    );
    let lines: Vec<_> = measures.iter().map(|bar| bar.right_barline).collect();
    use otofu_model::Barline::{Final, Regular};
    assert_eq!(lines, vec![Regular, Regular, Final]);
    assert_eq!(measures[2].closing_clef, Some(Clef::BASS));
    assert_eq!(starts(&session), began);

    // A score that ends on a short bar, completing a pickup, still does.
    let short = score(vec![vec![whole(1), bar(2, vec![c(dotted(HALF))])]]);
    let mut session = open(short, font_or_skip!());
    change(&mut session, 0, 0, metre(2, 4));
    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 4);
    assert_eq!(written(&measures[3], 1), vec![note(value(QUARTER))]);
}

#[test]
fn divide_leaves_bars_without_a_note_one_for_one() {
    let mut first = bar(1, vec![rest(value(HALF)), rest(value(HALF))]);
    first.voices[0].events[1].directions_mut().extend([
        dynamic("p", Beats::default()),
        dynamic("f", Beats::new(1, 4)),
    ]);
    let mut second = Measure::new(2);
    second.multiple_rest = Some(2);
    let mut third = bar(3, vec![rest(Duration::Measure)]);
    third.attributes.key = Some(Key::Fifths(2));
    third.left_barline = Some(otofu_model::Barline::RepeatStart);
    let fixture = score(vec![vec![first, second, third]]);
    let mut session = open(fixture, font_or_skip!());

    let edit = change(&mut session, 0, 0, metre(2, 4));

    assert_eq!(edit.select, Some(range(0, 0)));
    let measures = bars(&session, 0);
    assert_eq!(measures.len(), 3);
    for bar in measures {
        assert_eq!(written(bar, 1), vec![silence(Duration::Measure)]);
        assert_eq!(bar.multiple_rest, None);
    }
    // The first mark stood at the third beat, which is past the new bar.
    let offsets: Vec<_> = events(&measures[0], 1)[0]
        .directions()
        .iter()
        .map(|direction| direction.offset)
        .collect();
    assert_eq!(offsets, vec![Beats::default(), Beats::default()]);
    assert_eq!(measures[2].attributes.key, Some(Key::Fifths(2)));
    assert_eq!(
        measures[2].left_barline,
        Some(otofu_model::Barline::RepeatStart)
    );
}

#[test]
fn divide_undoes_exactly() {
    let quarters = |number| bar(number, (0..4).map(|_| c(value(QUARTER))).collect());
    let mut upper: Vec<Measure> = (1..=6).map(quarters).collect();
    upper[1] = bar(2, vec![c(value(HALF)), c(value(HALF))]);
    let mut lower: Vec<Measure> = (1..=6).map(quarters).collect();
    lower[0].attributes.clef = Some(Clef::BASS);
    for measures in [&mut upper, &mut lower] {
        // A run of declared rest that goes into the changed bars and one that
        // leaves them.
        measures[0].multiple_rest = Some(2);
        measures[3].multiple_rest = Some(3);
        measures[2].system_break = Some(Break::Page);
        measures[3].staff_size = Some(9000);
        measures[2].hidden_in_source = true;
    }
    let mut fixture = score(vec![upper, lower]);
    let held = &fixture.parts[0].staves[0].measures;
    let (from, to) = (events(&held[1], 1)[1].id(), events(&held[2], 1)[0].id());
    fixture.parts[0].spanners = vec![Spanner::new(SpannerKind::Slur, from, to)];
    fixture.assign_ids();
    let mut session = open(fixture, font_or_skip!());
    let began = starts(&session);

    // Bars 2 to 4, a quarter each way out of step with the new ones.
    change(&mut session, 1, 3, metre(5, 4));

    let measures = bars(&session, 1);
    assert_eq!(measures.len(), 6);
    let runs: Vec<_> = measures.iter().map(|bar| bar.multiple_rest).collect();
    assert_eq!(runs, vec![Some(1), None, None, None, Some(2), None]);
    assert_eq!(measures[2].system_break, Some(Break::Page));
    // It stood at beat nine of the run, which the third new bar starts after.
    assert_eq!(measures[2].staff_size, None);
    assert_eq!(measures[3].staff_size, Some(9000));
    assert!(!measures[2].hidden_in_source);
    assert_eq!(
        measures.iter().map(|bar| bar.number).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6]
    );
    assert_eq!(starts(&session), began);
}

/// The values each bar of the top staff writes its first voice with.
fn values(session: &Session) -> Vec<Vec<Duration>> {
    bars(session, 0)
        .iter()
        .map(|bar| {
            written(bar, 1)
                .into_iter()
                .map(|(duration, _)| duration)
                .collect()
        })
        .collect()
}

#[test]
fn divide_writes_dotted_values_where_the_metre_reads_them() {
    let font = font_or_skip!();
    let (quarter, eighth) = (value(QUARTER), value(EIGHTH));
    let (long, beat) = (dotted(HALF), dotted(QUARTER));

    // Two beats of three are one value from the second as from the first.
    let whole = || bar(1, vec![c(value(WHOLE))]);
    let mut session = open(score(vec![vec![whole(), whole()]]), font);
    change(&mut session, 0, 0, metre(3, 4));
    assert_eq!(
        values(&session)[..2],
        [vec![long], vec![quarter, value(HALF)]]
    );

    let font = font_or_skip!();
    // Two whole notes: bars of six eighths, then what is left of the second.
    let mut session = open(score(vec![vec![whole(), whole()]]), font);
    change(&mut session, 0, 0, metre(6, 8));
    assert_eq!(
        values(&session)[..2],
        [vec![long], vec![quarter, eighth, beat]]
    );

    let font = font_or_skip!();
    let mut breve = bar(1, vec![c(value(NoteValue::Breve))]);
    breve.attributes.time = Some(TimeSignature::new(4, 2));
    let mut session = open(score(vec![vec![breve]]), font);
    change(&mut session, 0, 0, metre(9, 8));
    assert_eq!(values(&session)[0], [long, beat]);
    assert_eq!(values(&session)[1][..2], [long, eighth]);

    let font = font_or_skip!();
    let first = bar(1, vec![c(quarter), c(long)]);
    let mut session = open(score(vec![vec![first, whole()]]), font);
    change(&mut session, 0, 0, metre(5, 4));
    // The whole note runs on from the fifth beat to the end of the next three.
    assert_eq!(values(&session)[0], [quarter, long, quarter]);
    assert_eq!(values(&session)[1][0], long);
}

#[test]
fn divide_keeps_the_voices_in_order() {
    let font = font_or_skip!();
    let two = |number| {
        voices(
            number,
            vec![
                (1, vec![c(value(WHOLE))]),
                (2, vec![c(value(HALF)), c(value(HALF))]),
            ],
        )
    };
    let lower = voices(1, vec![(2, vec![c(value(WHOLE))])]);
    let mut session = open(score(vec![vec![lower, two(2), two(3)]]), font);
    change(&mut session, 0, 0, metre(3, 4));
    for bar in bars(&session, 0) {
        let numbers: Vec<u8> = bar.voices.iter().map(|voice| voice.number).collect();
        assert!(numbers.is_sorted(), "{numbers:?}");
    }
}

#[test]
fn divide_leaves_common_time_as_it_is_drawn() {
    let font = font_or_skip!();
    let common = TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common);
    let mut beamed = c(value(EIGHTH));
    chord_of(&mut beamed).beams = vec![BeamAction::Begin];
    let mut ended = c(value(EIGHTH));
    chord_of(&mut ended).beams = vec![BeamAction::End];
    let mut first = bar(1, vec![beamed, ended, c(dotted(HALF))]);
    first.attributes.time = Some(common.clone());
    let quarters = |number| bar(number, (0..4).map(|_| c(value(QUARTER))).collect());
    let mut session = open(
        score(vec![vec![first, quarters(2), quarters(3), quarters(4)]]),
        font,
    );
    let before = json(&session);

    // The metre in force changes nothing, on the first bar or a later one.
    for at in [0, 2] {
        let edit = session
            .change_metre(&range(at, at), &common)
            .expect("the bars should take it");
        assert!(edit.commands.is_empty(), "{:?}", edit.commands);
    }

    // And it takes off a change, back to the symbol.
    change(&mut session, 1, 1, metre(2, 4));
    assert_ne!(json(&session), before);
    change(&mut session, 1, 1, common.clone());
    assert!(
        bars(&session, 0)[1..]
            .iter()
            .all(|bar| bar.attributes.time.is_none())
    );
    assert_eq!(bars(&session, 0)[0].attributes.time, Some(common));
}

#[test]
fn a_metre_is_drawn_as_asked_without_beaming_anew() {
    let font = font_or_skip!();
    let common = TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common);
    let drawn = |symbol| TimeSignature::new(4, 4).with_symbol(symbol);
    let mut beamed = c(value(EIGHTH));
    chord_of(&mut beamed).beams = vec![BeamAction::Begin];
    let mut ended = c(value(EIGHTH));
    chord_of(&mut ended).beams = vec![BeamAction::End];
    let mut first = bar(1, vec![beamed, ended, c(dotted(HALF))]);
    first.attributes.time = Some(TimeSignature::new(4, 4));
    let mut session = open(
        score(vec![vec![first, bar(2, vec![c(value(WHOLE))])]]),
        font,
    );
    let voices = bars(&session, 0)[0].voices.clone();

    change(&mut session, 0, 0, drawn(TimeSymbol::Common));
    assert_eq!(bars(&session, 0)[0].attributes.time, Some(common));
    assert_eq!(bars(&session, 0)[0].voices, voices);
    // One bar later as numbers again, over the C before it.
    change(&mut session, 1, 1, drawn(TimeSymbol::Numeric));
    assert_eq!(
        bars(&session, 0)[1].attributes.time,
        Some(TimeSignature::new(4, 4))
    );
}

#[test]
fn divide_needs_a_unit_a_note_can_have() {
    let font = font_or_skip!();
    let session = open(score(vec![vec![bar(1, vec![c(value(WHOLE))])]]), font);
    for unit in [0, 3] {
        let edit = session
            .change_metre(&range(0, 0), &metre(4, unit))
            .expect("nothing is asked for");
        assert!(edit.commands.is_empty());
    }
}

/// How long each bar lasts in playback, in eighths.
fn eighths(session: &Session) -> Vec<u64> {
    bar_lengths(session.score())
        .iter()
        .map(|length| length / (PPQ / 2))
        .collect()
}

/// Every note with the moments it starts at, repeats played.
fn played(session: &Session) -> Vec<(Id, u64, String)> {
    let order = played_order(session.score());
    let mut starts: Vec<_> = perform(session.score(), &order)
        .notes
        .into_iter()
        .map(|note| (note.id, note.start, format!("{:?}", note.key)))
        .collect();
    starts.sort();
    starts
}

fn wholes(count: u32) -> Vec<Measure> {
    (1..=count)
        .map(|number| bar(number, vec![c(value(WHOLE))]))
        .collect()
}

#[test]
fn edge_repeat_leaves_a_short_bar() {
    let font = font_or_skip!();
    let mut upper = wholes(5);
    let mut lower = wholes(5);
    for measures in [&mut upper, &mut lower] {
        measures[1].left_barline = Some(Barline::RepeatStart);
        measures[2].ending_start = Some(vec![1]);
        measures[2].ending_stop = Some(EndingStop::Hooked);
        measures[2].right_barline = Barline::RepeatEnd;
        measures[2].repeat_times = Some(2);
        measures[3].ending_start = Some(vec![2]);
        measures[3].ending_stop = Some(EndingStop::Open);
    }
    let mut session = open(score(vec![upper, lower]), font);
    let began = played(&session);

    change(&mut session, 0, 0, metre(3, 4));

    // One bar before the repeat, one in it, one in each ending and one after,
    // each of four beats: three and what is left over, but for the last.
    assert_eq!(eighths(&session), vec![6, 2, 6, 2, 6, 2, 6, 2, 6, 6]);
    assert_eq!(played(&session), began);
    for part in 0..2 {
        let measures = bars(&session, part);
        let at = |found: fn(&Measure) -> bool| -> Vec<usize> {
            (0..measures.len())
                .filter(|&at| found(&measures[at]))
                .collect()
        };
        assert_eq!(at(|bar| bar.left_barline.is_some()), vec![2]);
        assert_eq!(at(|bar| bar.ending_start.is_some()), vec![4, 6]);
        assert_eq!(at(|bar| bar.ending_stop.is_some()), vec![5, 7]);
        assert_eq!(at(|bar| bar.right_barline == Barline::RepeatEnd), vec![5]);
        assert_eq!(at(|bar| bar.repeat_times == Some(2)), vec![5]);
        assert_eq!(at(|bar| bar.right_barline == Barline::Final), vec![9]);
    }
}

#[test]
fn edge_repeat_ending_the_score_is_not_filled() {
    let font = font_or_skip!();
    let mut fixture = score(vec![wholes(2)]);
    fixture.parts[0].staves[0].measures[1].right_barline = Barline::RepeatEnd;
    let mut session = open(fixture, font);
    let began = played(&session);

    change(&mut session, 0, 0, metre(3, 4));

    assert_eq!(eighths(&session), vec![6, 6, 4]);
    assert_eq!(played(&session), began);
}

#[test]
fn edge_silent_short_bar_keeps_its_length() {
    let font = font_or_skip!();
    let measures = || {
        let mut measures = wholes(3);
        measures[1] = bar(2, vec![rest(Duration::Measure)]);
        measures[1].right_barline = Barline::RepeatEnd;
        measures
    };
    let mut session = open(score(vec![measures(), measures()]), font);
    let began = played(&session);

    change(&mut session, 0, 0, metre(3, 4));

    // A whole-bar rest there would last three beats and delay what follows.
    assert_eq!(eighths(&session), vec![6, 6, 4, 6, 6]);
    for part in 0..2 {
        assert_eq!(
            written(&bars(&session, part)[2], 1),
            vec![silence(value(HALF))]
        );
    }
    assert_eq!(played(&session), began);
}

#[test]
fn edge_key_change_stays_on_a_barline() {
    let font = font_or_skip!();
    let mut upper = wholes(4);
    let mut signed = sharp(value(WHOLE));
    chord_of(&mut signed).notes[0].accidental = Some(Accidental::Sharp);
    upper[1] = bar(2, vec![signed]);
    upper[2] = bar(3, vec![sharp(value(WHOLE))]);
    upper[2].attributes.key = Some(Key::Fifths(1));
    // Only the upper staff states the change.
    let lower = wholes(4);
    let mut session = open(score(vec![upper, lower]), font);
    let began = starts(&session);

    change(&mut session, 0, 0, metre(3, 4));

    assert_eq!(eighths(&session), vec![6, 6, 4, 6, 6, 6]);
    assert_eq!(starts(&session), began);
    let stated: Vec<_> = bars(&session, 0)
        .iter()
        .map(|bar| bar.attributes.key.clone())
        .collect();
    assert_eq!(
        stated,
        vec![
            Some(Key::C_MAJOR),
            None,
            None,
            Some(Key::Fifths(1)),
            None,
            None
        ]
    );
    // The F sharp before the change keeps its sign on the first piece.
    let signs: Vec<_> = bars(&session, 0)[1..4]
        .iter()
        .flat_map(|bar| events(bar, 1))
        .map(|event| notes(event)[0].accidental)
        .collect();
    assert_eq!(signs, vec![None, Some(Accidental::Sharp), None, None]);
}

#[test]
fn edge_pickup_stays() {
    let font = font_or_skip!();
    let mut beamed = [c(value(EIGHTH)), c(value(EIGHTH))];
    chord_of(&mut beamed[0]).beams = vec![BeamAction::Begin];
    chord_of(&mut beamed[1]).beams = vec![BeamAction::End];
    *beamed[1].clef_change_mut() = Some(Clef::ALTO);
    let mut upper = wholes(3);
    upper[0] = bar(0, beamed.to_vec());
    let mut lower = wholes(3);
    lower[0] = bar(0, vec![rest(Duration::Measure)]);
    let fixture = score(vec![upper, lower]);
    let kept: Vec<_> = fixture
        .parts
        .iter()
        .map(|part| part.staves[0].measures[0].voices.clone())
        .collect();
    let mut session = open(fixture, font);
    let began = starts(&session);

    change(&mut session, 0, 0, metre(3, 4));

    assert_eq!(eighths(&session), vec![2, 6, 6, 6]);
    assert_eq!(starts(&session), began);
    for (part, voices) in kept.iter().enumerate() {
        let first = &bars(&session, part)[0];
        assert_eq!(&first.voices, voices);
        assert_eq!(first.attributes.time, Some(TimeSignature::new(3, 4)));
        assert_eq!(first.attributes.clef, Some(Clef::TREBLE));
    }
    // The clef written in the pickup is not written again after it.
    assert!(
        bars(&session, 0)[1..].iter().all(|bar| {
            bar.attributes.clef.is_none() && events(bar, 1)[0].clef_change().is_none()
        })
    );
}

#[test]
fn edge_last_bar_completing_a_pickup_stays_short() {
    let font = font_or_skip!();
    let mut measures = wholes(4);
    measures[0] = bar(0, vec![c(value(QUARTER))]);
    measures[3] = bar(3, vec![c(dotted(HALF))]);
    let mut session = open(score(vec![measures]), font);
    let began = starts(&session);

    change(&mut session, 0, 0, metre(3, 4));

    assert_eq!(eighths(&session), vec![2, 6, 6, 6, 4]);
    assert_eq!(written(&bars(&session, 0)[4], 1), vec![note(value(HALF))]);
    assert_eq!(starts(&session), began);
}

#[test]
fn edge_empty_score_keeps_its_bars() {
    let font = font_or_skip!();
    let empty = |number| bar(number, vec![rest(Duration::Measure)]);
    let score_of = |notes: u32| {
        let mut measures = wholes(notes);
        measures.extend((notes + 1..=32).map(empty));
        score(vec![measures.clone(), measures])
    };
    let mut session = open(score_of(0), font);
    change(&mut session, 0, 0, metre(3, 4));
    for part in 0..2 {
        assert_eq!(bars(&session, part).len(), 32);
        assert!(
            bars(&session, part)
                .iter()
                .all(|bar| written(bar, 1) == vec![silence(Duration::Measure)])
        );
    }

    // The music before them is divided and filled out, and they stay as many.
    let font = font_or_skip!();
    let mut session = open(score_of(2), font);
    let began = starts(&session);
    change(&mut session, 0, 0, metre(3, 4));
    assert_eq!(eighths(&session), vec![6; 33]);
    assert_eq!(starts(&session), began);
    let measures = bars(&session, 1);
    assert_eq!(
        written(&measures[2], 1),
        vec![note(value(HALF)), silence(value(QUARTER))]
    );
    assert!(
        measures[3..]
            .iter()
            .all(|bar| written(bar, 1) == vec![silence(Duration::Measure)])
    );
    assert_eq!(
        measures.iter().map(|bar| bar.number).collect::<Vec<_>>(),
        (1..=33).collect::<Vec<_>>()
    );
    assert_eq!(measures[32].right_barline, Barline::Final);

    // Before a sign that has to stay on a barline, the bar stays short.
    let font = font_or_skip!();
    let mut signed = score_of(2);
    for part in &mut signed.parts {
        part.staves[0].measures[1].right_barline = Barline::Double;
    }
    let mut session = open(signed, font);
    change(&mut session, 0, 0, metre(3, 4));
    assert_eq!(eighths(&session)[..4], [6, 6, 4, 6]);
    assert_eq!(bars(&session, 0).len(), 33);
    assert_eq!(bars(&session, 0)[2].right_barline, Barline::Double);
}

#[test]
fn edge_part_view_gathers_rests() {
    let font = font_or_skip!();
    let mut resting: Vec<Measure> = (1..=5)
        .map(|number| bar(number, vec![rest(value(HALF)), rest(value(HALF))]))
        .collect();
    resting[0].multiple_rest = Some(2);
    let mut session = open(score(vec![wholes(5), resting]), font);
    let part = session.score().parts[1].id;

    change(&mut session, 0, 0, metre(2, 4));

    session.set_view(View::Part(part)).expect("a part");
    let lower = BarRange::one(BarAt {
        part: 1,
        staff: 0,
        measure: 0,
    });
    let held = session.bars_held(&lower).expect("drawn");
    assert_eq!((held.first, held.last), (1, 10));
}

#[test]
fn edge_slurred_notes_perform_equally() {
    let font = font_or_skip!();
    let mut fixture = score(vec![vec![
        bar(1, vec![c(value(HALF)), c(value(HALF))]),
        bar(
            2,
            vec![c(value(QUARTER)), c(value(HALF)), c(value(QUARTER))],
        ),
    ]]);
    let held = &fixture.parts[0].staves[0].measures;
    let (from, to) = (events(&held[0], 1)[0].id(), events(&held[1], 1)[2].id());
    fixture.parts[0].spanners = vec![Spanner::new(SpannerKind::Slur, from, to)];
    fixture.assign_ids();
    let mut session = open(fixture, font);
    let began = perform(session.score(), &[0, 1]).notes;

    change(&mut session, 0, 0, metre(3, 4));

    // The second and third notes are each split at a new barline.
    assert_eq!(curves(&session).len(), 3);
    assert_eq!(perform(session.score(), &[0, 1, 2]).notes, began);
}

/// One part under `time`, its bars holding these events, with a tie from each
/// pair of (bar, event) to the other, note by note.
fn tied_score(time: (u8, u8), held: Vec<Vec<Event>>, ties: &[[(usize, usize); 2]]) -> Score {
    let mut measures: Vec<Measure> = (1..)
        .zip(held)
        .map(|(number, events)| bar(number, events))
        .collect();
    measures[0].attributes.time = Some(TimeSignature::new(time.0, time.1));
    let mut fixture = score(vec![measures]);
    let measures = &fixture.parts[0].staves[0].measures;
    let spanners: Vec<Spanner> = ties
        .iter()
        .flat_map(|&[from, to]| {
            let held = |(bar, event): (usize, usize)| notes(&events(&measures[bar], 1)[event]);
            held(from)
                .iter()
                .zip(held(to))
                .map(|(from, to)| Spanner::new(SpannerKind::Tie, from.id, to.id))
        })
        .collect();
    fixture.parts[0].spanners = spanners;
    fixture.assign_ids();
    fixture
}

/// Divides the whole score into `through` and back into `time`.
fn there_and_back(session: &mut Session, through: (u8, u8), time: (u8, u8)) {
    let last = session.score().measure_count() - 1;
    change(session, 0, last, metre(through.0, through.1));
    let last = session.score().measure_count() - 1;
    change(session, 0, last, metre(time.0, time.1));
}

#[test]
fn join_there_and_back_restores_the_notes() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let fermata = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    let mut signed = chord(&[(Step::F, 4), (Step::A, 4)], value(HALF));
    {
        let held = chord_of(&mut signed);
        held.notes[0] = Note::new(Pitch::new(Step::F, 1, 4));
        held.notes[0].accidental = Some(Accidental::Sharp);
        held.articulations = vec![
            Articulation::Staccato,
            Articulation::BreathMark(BreathShape::Comma),
        ];
        held.fermata = fermata;
    }
    let mut sung = c(value(HALF));
    chord_of(&mut sung).lyrics = vec![Lyric {
        number: 1,
        text: "la".to_owned(),
        syllabic: Syllabic::Single,
        extend: false,
        align: LyricAlign::Center,
    }];
    let mut fixture = score(vec![
        vec![
            bar(1, vec![c(value(HALF)), signed]),
            bar(2, vec![c(value(QUARTER)), sung, c(value(QUARTER))]),
            bar(3, vec![c(value(WHOLE))]),
        ],
        // Through 3/4 the second of these is cut into two quarters tied inside
        // a bar and a half tied over the barline.
        wholes(3),
    ]);
    let measures = &fixture.parts[0].staves[0].measures;
    let held = |bar: usize, event: usize| &events(&measures[bar], 1)[event];
    let note = |bar, event| notes(held(bar, event))[0].id;
    // Curves on notes that are split, which the pieces pass on and hand back.
    fixture.parts[0].spanners = vec![
        Spanner::new(SpannerKind::TrillLine, held(0, 1).id(), held(0, 1).id()),
        Spanner::new(
            SpannerKind::OctaveLine { octaves: 1 },
            held(1, 0).id(),
            held(1, 1).id(),
        ),
        Spanner::new(SpannerKind::Slur, held(1, 1).id(), held(2, 0).id()),
        Spanner::new(
            SpannerKind::Glissando {
                line: otofu_model::GlissandoLine::Straight,
            },
            note(1, 1),
            note(1, 2),
        ),
    ];
    fixture.assign_ids();

    // The quarters of 1/4 make chains over several barlines. The half from the
    // second beat stands off the grid that values are chosen on.
    for through in [(3, 4), (2, 4), (1, 4), (6, 8), (3, 8)] {
        let mut session = open(fixture.clone(), font().expect("just found"));
        let began = json(&session);
        there_and_back(&mut session, through, (4, 4));
        assert_eq!(json(&session), began, "through {through:?}");
    }
}

#[test]
fn join_restores_a_note_written_off_the_grid() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let restores = |fixture: Score, through: (u8, u8), time: (u8, u8)| {
        let mut session = open(fixture, font().expect("just found"));
        let began = (values(&session), json(&session));
        there_and_back(&mut session, through, time);
        assert_eq!(values(&session), began.0, "through {through:?}");
        assert_eq!(json(&session), began.1, "through {through:?}");
    };
    // A dotted half from the second beat, and in the last bar one that is
    // tied on over the next barline.
    let late = || vec![c(value(QUARTER)), c(dotted(HALF))];
    let fixture = tied_score(
        (4, 4),
        vec![late(), late(), late(), vec![c(value(WHOLE))]],
        &[[(2, 1), (3, 0)]],
    );
    for through in [(2, 4), (1, 4)] {
        restores(fixture.clone(), through, (4, 4));
    }
    let fixture = tied_score((4, 4), vec![late(), late(), late()], &[]);
    restores(fixture, (3, 8), (4, 4));
    // In a compound metre a value of whole beats may start on any of them.
    let late = || vec![c(dotted(QUARTER)), c(dotted(HALF))];
    restores(tied_score((9, 8), vec![late()], &[]), (3, 8), (9, 8));
}

#[test]
fn join_leaves_a_note_with_its_own_marks() {
    let font = font_or_skip!();
    type Mark = fn(&mut Chord, &mut Chord);
    let pairs: [(&str, Mark); 17] = [
        ("nothing", |_, _| {}),
        // Asked of a beam, which the joined note no longer stands under.
        ("flat beam", |_, later| later.flat_beam = true),
        ("articulation", |_, later| {
            later.articulations = vec![Articulation::Accent];
        }),
        ("lyric", |_, later| {
            later.lyrics = vec![Lyric {
                number: 1,
                text: "la".to_owned(),
                syllabic: Syllabic::Single,
                extend: false,
                align: LyricAlign::Center,
            }];
        }),
        ("fingering", |_, later| {
            later.notes[0].fingering = Some(Fingering {
                text: "2".to_owned(),
                placement: None,
            });
        }),
        ("grace", |_, later| {
            later.graces = vec![Grace {
                id: Id::UNASSIGNED,
                notes: vec![Note::new(Pitch::new(Step::E, 0, 4))],
                value: EIGHTH,
                slash: true,
                staff_shift: 0,
            }];
        }),
        ("accidental", |_, later| {
            later.notes[0].accidental = Some(Accidental::Natural);
        }),
        ("direction", |_, later| {
            later.directions = vec![dynamic("f", Beats::default())];
        }),
        ("clef", |_, later| later.clef_change = Some(Clef::BASS)),
        ("own staff", |_, later| later.staff_shift = 1),
        ("head", |_, later| {
            later.notes[0].head = otofu_model::NoteheadShape::Diamond;
        }),
        ("other pitch", |_, later| {
            later.notes[0] = Note::new(Pitch::new(Step::D, 0, 5));
        }),
        ("untied note", |first, later| {
            first.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
            later.notes.push(Note::new(Pitch::new(Step::E, 0, 5)));
        }),
        // What the first says at its end would be lost.
        ("fermata before", |first, _| {
            first.fermata = Some(Fermata {
                shape: FermataShape::Normal,
                placement: None,
            });
        }),
        ("breath before", |first, _| {
            first.articulations = vec![Articulation::BreathMark(BreathShape::Comma)];
        }),
        // Curves, which are added below.
        ("slurred pair", |_, _| {}),
        ("line from the second", |_, _| {}),
    ];
    // Each pair is a half in one bar of 2/4 tied to a half in the next, which
    // one bar of 4/4 holds as a whole note.
    let held = pairs
        .iter()
        .flat_map(|(_, mark)| {
            let (mut first, mut later) = (c(value(HALF)), c(value(HALF)));
            mark(chord_of(&mut first), chord_of(&mut later));
            [vec![first], vec![later]]
        })
        .collect();
    let ties: Vec<_> = (0..pairs.len())
        .map(|pair| [(2 * pair, 0), (2 * pair + 1, 0)])
        .collect();
    let mut fixture = tied_score((2, 4), held, &ties);
    if let Some(at) = pairs.iter().position(|(name, _)| *name == "untied note") {
        let lost = notes(&events(&fixture.parts[0].staves[0].measures[2 * at], 1)[0])[1].id;
        fixture.parts[0].spanners.retain(|curve| curve.from != lost);
    }
    let measures = &fixture.parts[0].staves[0].measures;
    let chord_at = |name: &str, later: usize| {
        let at = pairs.iter().position(|(pair, _)| *pair == name);
        &events(&measures[2 * at.expect("a pair") + later], 1)[0]
    };
    let curves_added = [
        Spanner::new(
            SpannerKind::Slur,
            chord_at("slurred pair", 0).id(),
            chord_at("slurred pair", 1).id(),
        ),
        Spanner::new(
            SpannerKind::TrillLine,
            chord_at("line from the second", 1).id(),
            chord_at("line from the second", 1).id(),
        ),
    ];
    fixture.parts[0].spanners.extend(curves_added);
    fixture.assign_ids();
    let mut session = open(fixture, font);

    change(&mut session, 0, 2 * pairs.len() - 1, metre(4, 4));

    for ((name, _), bar) in pairs.iter().zip(values(&session)) {
        let wanted = if ["nothing", "flat beam"].contains(name) {
            vec![value(WHOLE)]
        } else {
            vec![value(HALF), value(HALF)]
        };
        assert_eq!(bar, wanted, "{name}");
    }
}

#[test]
fn join_moves_the_curves_of_the_note_it_takes_in() {
    let font = font_or_skip!();
    let mut fixture = tied_score(
        (2, 4),
        vec![
            vec![c(value(HALF))],
            vec![c(value(HALF))],
            vec![c(value(HALF))],
            vec![c(value(HALF))],
        ],
        &[[(1, 0), (2, 0)], [(2, 0), (3, 0)]],
    );
    let measures = &fixture.parts[0].staves[0].measures;
    let held = |bar: usize| &events(&measures[bar], 1)[0];
    let ids: Vec<Id> = (0..4).map(|bar| held(bar).id()).collect();
    let pitched: Vec<Id> = (0..4).map(|bar| notes(held(bar))[0].id).collect();
    let line = SpannerKind::OctaveLine { octaves: 1 };
    // Both end on the second of the halves that become one whole note, which is
    // also tied into from the bar before.
    fixture.parts[0].spanners.extend([
        Spanner::new(SpannerKind::Slur, ids[0], ids[3]),
        Spanner::new(line, ids[0], ids[3]),
    ]);
    fixture.assign_ids();
    let mut session = open(fixture, font);

    change(&mut session, 0, 3, metre(4, 4));

    assert_eq!(values(&session), [vec![value(HALF); 2], vec![value(WHOLE)]]);
    assert_eq!(
        curves(&session),
        vec![
            (SpannerKind::Tie, pitched[1], pitched[2]),
            (SpannerKind::Slur, ids[0], ids[2]),
            (line, ids[0], ids[2]),
        ]
    );
}

#[test]
fn join_leaves_lengths_no_note_has() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let into_common_time = |fixture: Score| {
        let mut session = open(fixture, font().expect("just found"));
        let last = session.score().measure_count() - 1;
        change(&mut session, 0, last, metre(4, 4));
        values(&session)
    };
    let (half, quarter, eighth) = (value(HALF), value(QUARTER), value(EIGHTH));
    let long = dotted(QUARTER);

    // Five eighths are no value.
    let fixture = tied_score(
        (2, 4),
        vec![vec![c(half)], vec![c(eighth), c(long)]],
        &[[(0, 0), (1, 0)]],
    );
    assert_eq!(into_common_time(fixture), [[half, eighth, long]]);
    // A half from the second eighth would hide the third beat.
    let fixture = tied_score(
        (2, 4),
        vec![vec![c(eighth), c(long)], vec![c(eighth), c(long)]],
        &[[(0, 1), (1, 0)]],
    );
    assert_eq!(into_common_time(fixture), [[eighth, long, eighth, long]]);
    // A tie that stood inside a bar is not one a barline made.
    let fixture = tied_score(
        (2, 4),
        vec![vec![c(quarter), c(quarter)], vec![c(half)]],
        &[[(0, 0), (0, 1)]],
    );
    assert_eq!(into_common_time(fixture), [[quarter, quarter, half]]);

    // Two quarters tied inside a bar are not how a half is written there, so
    // they are not part of one note with what follows over the barline.
    let fixture = tied_score(
        (2, 4),
        vec![vec![c(quarter), c(quarter)], vec![c(half)]],
        &[[(0, 0), (0, 1)], [(0, 1), (1, 0)]],
    );
    assert_eq!(into_common_time(fixture), [[quarter, quarter, half]]);
    // These are how a half from the second beat of 3/4 is written, but no tie
    // of theirs stood over a barline.
    let fixture = tied_score(
        (3, 4),
        vec![vec![c(quarter), c(quarter), c(quarter)]],
        &[[(0, 1), (0, 2)]],
    );
    // The last is the rest that fills the bar.
    assert_eq!(into_common_time(fixture), [[quarter; 4]]);
}

/// The metres each fixture is divided into.
const METRES: [(&[u8], u8); 5] = [(&[3], 4), (&[2], 4), (&[6], 8), (&[5], 8), (&[3, 2], 8)];

/// Fixtures of plain music, of which at least one metre has to work, so that a
/// refusal cannot hide a failure.
const PLAIN: [&str; 6] = [
    "articulations",
    "beams",
    "chord",
    "single_voice",
    "slurs",
    "piano_two_staves",
];

/// Where a fixture's tempos change, though every mark keeps its moment.
const OTHER_TEMPOS: [(&str, u8, u8); 7] = [
    // A split note holds its fermata on the last piece alone.
    ("fermatas", 3, 4),
    ("fermatas", 6, 8),
    ("fermatas", 5, 8),
    // Playback reads a tempo word by the beat of the metre.
    ("directions", 6, 8),
    ("directions", 5, 8),
    ("text_runs", 6, 8),
    ("text_runs", 5, 8),
];

/// What the staves of a bar say has to stay on a barline after it.
fn closes(score: &Score, at: usize, keys: &mut [Key]) -> bool {
    let staves = score.parts.iter().flat_map(|part| &part.staves);
    let mut found = false;
    for (staff, key) in staves.zip(keys) {
        let bar = &staff.measures[at];
        if let Some(stated) = &bar.attributes.key {
            *key = stated.clone();
        }
        found |= bar.right_barline != Barline::Regular || bar.ending_stop.is_some();
        if let Some(next) = staff.measures.get(at + 1) {
            found |= next.ending_start.is_some()
                || next
                    .left_barline
                    .is_some_and(|line| line != Barline::Regular)
                || next.attributes.key.as_ref().is_some_and(|next| next != key)
                || next.attributes.switch.is_some();
        }
    }
    found
}

/// The bars from the first up to the next change of metre.
fn run_of(score: &Score) -> usize {
    let staves = || score.parts.iter().flat_map(|part| &part.staves);
    let len = score.measure_count();
    (1..len)
        .find(|&at| {
            staves().any(|staff| {
                let mut stated = staff.measures[..at]
                    .iter()
                    .filter_map(|bar| bar.attributes.time.as_ref());
                let held = stated.next_back().cloned();
                let next = staff.measures[at].attributes.time.as_ref();
                next.is_some_and(|next| Some(next) != held.as_ref())
            })
        })
        .unwrap_or(len)
}

/// The metre each staff has in each of the first `count` bars.
fn metres_of(score: &Score, count: usize) -> Vec<TimeSignature> {
    let mut found = Vec::new();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        for bar in &staff.measures[..count] {
            time = bar.attributes.time.clone().unwrap_or(time);
            found.push(time.clone());
        }
    }
    found
}

/// Each note with the pieces tied to it and how long they are written
/// together.
fn chains(score: &Score) -> HashMap<Id, (Vec<Id>, Beats)> {
    let mut lengths = HashMap::new();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        let mut time = TimeSignature::new(4, 4);
        for bar in &staff.measures {
            time = bar.attributes.time.clone().unwrap_or(time);
            for event in bar.voices.iter().flat_map(|voice| &voice.events) {
                if let Event::Chord(chord) = event {
                    let length = event.whole_notes(&time);
                    lengths.extend(chord.notes.iter().map(|note| (note.id, length)));
                }
            }
        }
    }
    let mut tied = HashMap::new();
    for curve in score.parts.iter().flat_map(|part| &part.spanners) {
        if curve.kind == SpannerKind::Tie {
            tied.entry(curve.from).or_insert(curve.to);
        }
    }
    lengths
        .keys()
        .map(|&head| {
            let mut pieces = vec![head];
            while let Some(&next) = tied.get(&pieces[pieces.len() - 1])
                && !pieces.contains(&next)
            {
                pieces.push(next);
            }
            let written = pieces.iter().filter_map(|id| lengths.get(id)).sum();
            (head, (pieces, written))
        })
        .collect()
}

/// What a divided score has to keep of the one it was made from.
fn check(name: &str, old: &Score, new: &Score, time: &TimeSignature) {
    let count = run_of(new);
    let full = time.measure_length();
    let before = metres_of(old, run_of(old));
    // Bars of the right length stay as they are, short ones included.
    if before.iter().any(|metre| metre.measure_length() != full) {
        let ticks = (full * Beats::from_integer(4 * PPQ as i64)).to_integer() as u64;
        let lengths = bar_lengths(new);
        let first = old.parts[0].staves[0].measures[0].voices.clone();
        let pickup = new.parts[0].staves[0].measures[0].voices == first && lengths[0] < ticks;
        let staves = new.parts.iter().map(|part| part.staves.len()).sum();
        let mut keys = vec![Key::C_MAJOR; staves];
        for (at, &length) in lengths.iter().enumerate().take(count) {
            let last = closes(new, at, &mut keys) || at + 1 == count;
            assert!(length <= ticks, "{name}: bar {at} is overfull");
            if !last && !(at == 0 && pickup) {
                assert_eq!(length, ticks, "{name}: bar {at} is short");
            }
        }
    }

    let order = |score: &Score| -> Vec<usize> { (0..score.measure_count()).collect() };
    let noted = old.parts.iter().flat_map(|part| &part.staves).any(|staff| {
        staff.measures[..run_of(old)]
            .iter()
            .flat_map(|bar| &bar.voices)
            .flat_map(|voice| &voice.events)
            .any(|event| matches!(event, Event::Chord(_)))
    });
    if !noted || played_order(old) != order(old) {
        return;
    }
    assert_eq!(played_order(new), order(new), "{name}");
    let (was, is) = (perform(old, &order(old)), perform(new, &order(new)));
    // The filled end plays on past the old one, where a hold may still let go.
    let end: u64 = bar_lengths(old).iter().sum();
    let mut tempos = is.tempos.clone();
    tempos.retain(|tempo| tempo.at < end);
    let other = OTHER_TEMPOS.contains(&(name, time.beats(), time.beat_type()));
    assert_eq!(was.tempos != tempos, other, "{name}: {tempos:?}");
    let (old_chains, new_chains) = (chains(old), chains(new));
    let mut held: HashMap<Id, _> = is.notes.iter().map(|note| (note.id, note)).collect();
    assert_eq!(was.notes.len(), is.notes.len(), "{name}: notes");
    for note in &was.notes {
        let now = held.remove(&note.id).expect(name);
        assert_eq!((now.key, now.start), (note.key, note.start), "{name}");
        assert_eq!(now.velocity, note.velocity, "{name}: {note:?}");
        // A grace note has no chain.
        let (Some(old_chain), Some(new_chain)) =
            (old_chains.get(&note.id), new_chains.get(&note.id))
        else {
            assert_eq!(now.length, note.length, "{name}: {note:?}");
            continue;
        };
        if old_chain.0 == new_chain.0 {
            assert_eq!(now.length, note.length, "{name}: {note:?}");
        } else {
            assert_eq!(new_chain.1, old_chain.1, "{name}: {note:?}");
        }
    }
}

/// Sets the first bar of one fixture free, then divides it into 3/4.
fn freed(name: &str, session: &mut Session) -> String {
    let case = format!("{name} free, then 3/4");
    let (old, before) = (session.score().clone(), json(session));
    let mut steps = 0;
    for time in [TimeSignature::Free, metre(3, 4)] {
        let edit = match session.change_metre(&range(0, 0), &time) {
            Ok(edit) => edit,
            Err(refusal) => return format!("{case}: refused, {refusal:?}"),
        };
        if !edit.commands.is_empty() {
            session.apply(edit.commands).expect(&case);
            assert_eq!(lint(session.score()), Vec::new(), "{case}");
            steps += 1;
        }
    }
    check(name, &old, session.score(), &metre(3, 4));
    for _ in 0..steps {
        session.undo().expect(&case);
    }
    assert_eq!(json(session), before, "{case}: undo");
    format!("{case}: divided")
}

/// Divides one fixture into each of [`METRES`], answering what came of it.
fn divided(name: &str, fixture: Score, font: SmuflFont) -> Vec<String> {
    let mut session = open(fixture, font);
    let before = json(&session);
    let mut found: Vec<String> = METRES
        .iter()
        .map(|&(groups, unit)| {
            let time = TimeSignature::grouped(groups.to_vec(), unit);
            let beats: Vec<String> = groups.iter().map(u8::to_string).collect();
            let case = format!("{name} {}/{unit}", beats.join("+"));
            let old = session.score().clone();
            let edit = match session.change_metre(&range(0, 0), &time) {
                Ok(edit) => edit,
                Err(refusal) => return format!("{case}: refused, {refusal:?}"),
            };
            if edit.commands.is_empty() {
                return format!("{case}: unchanged");
            }
            session.apply(edit.commands).expect(&case);
            assert_eq!(lint(session.score()), Vec::new(), "{case}");
            check(name, &old, session.score(), &time);
            session.undo().expect(&case);
            assert_eq!(json(&session), before, "{case}: undo");
            format!("{case}: divided")
        })
        .collect();
    found.push(freed(name, &mut session));
    found
}

#[test]
fn every_fixture_keeps_its_starts() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../otofu-musicxml/tests/fixtures");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .expect("the fixtures are there")
        .map(|entry| entry.expect("a fixture").path())
        .collect();
    files.sort();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    let mut outcomes: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut found = Vec::new();
            while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                let name = file.file_stem().and_then(|stem| stem.to_str());
                let name = name.expect("a name");
                let fixture = otofu_musicxml::read_file(file).expect(name);
                found.extend(divided(name, fixture, font().expect("just found")));
            }
            found
        };
        let held: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        held.into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    outcomes.sort();
    println!("{}", outcomes.join("\n"));
    let ended = |how: &str| {
        outcomes
            .iter()
            .filter(|outcome| outcome.contains(how))
            .count()
    };
    println!(
        "{} divided, {} unchanged, {} refused",
        ended(": divided"),
        ended(": unchanged"),
        ended(": refused")
    );
    assert_eq!(outcomes.len(), files.len() * (METRES.len() + 1));
    for name in PLAIN {
        assert!(
            outcomes
                .iter()
                .any(|outcome| outcome.starts_with(&format!("{name} "))
                    && outcome.ends_with(": divided")),
            "{name} is never divided"
        );
        let freed = format!("{name} free, then 3/4: divided");
        assert!(outcomes.contains(&freed), "{freed}");
    }
}

#[test]
fn divide_keeps_cross_staff_voices_through_musicxml() {
    let font = font_or_skip!();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../otofu-musicxml/tests/fixtures/cross_staff_beam.musicxml"
    );
    let fixture = otofu_musicxml::read_file(Path::new(file)).expect("the fixture reads");
    let mut session = open(fixture, font);
    change(&mut session, 0, 0, metre(3, 4));

    // The new metre takes the written beams off, which used to be all that told
    // the reader which staff a voice crossing to the other one belongs to.
    let xml = otofu_musicxml::write_score(session.score(), &Default::default());
    assert!(!xml.contains("<beam"));
    let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
    let voices = |score: &Score| -> Vec<(u8, Beats, i8)> {
        let staves = score.parts.iter().flat_map(|part| &part.staves);
        staves
            .flat_map(|staff| &staff.measures)
            .flat_map(|bar| &bar.voices)
            .flat_map(|voice| {
                let time = TimeSignature::new(3, 4);
                voice.events.iter().map(move |event| {
                    let shift = match event {
                        Event::Chord(chord) => chord.staff_shift,
                        Event::Rest(_) => 0,
                    };
                    (voice.number, event.whole_notes(&time), shift)
                })
            })
            .collect()
    };
    assert!(
        voices(session.score())
            .iter()
            .any(|&(.., shift)| shift != 0)
    );
    assert_eq!(voices(&back), voices(session.score()));
}

/// As a B flat clarinet transposes.
const B_FLAT: Transpose = Transpose {
    chromatic: -2,
    diatonic: -1,
    octave_change: 0,
};

/// A part of two staves, each the bars of `held`, beside a part of one that
/// plays them too.
fn three_staves(held: impl Fn() -> Vec<Measure>) -> Score {
    let mut score = score(vec![held(), held(), held()]);
    let lower = score.parts.remove(1).staves.remove(0);
    score.parts[0].staves.push(lower);
    score
}

/// Gives the first part another instrument from the measure `at`, on every
/// staff, with the concert key of C as that instrument writes it.
fn switch(score: &mut Score, at: usize, transpose: Option<Transpose>) {
    let key = transpose.map_or(Key::C_MAJOR, |by| by.written_key(&Key::C_MAJOR));
    for staff in &mut score.parts[0].staves {
        staff.measures[at].attributes.switch = Some(InstrumentSwitch {
            transpose,
            ..InstrumentSwitch::default()
        });
        staff.measures[at].attributes.key = Some(key.clone());
    }
}

/// The measures of the first part that state another instrument, with its
/// transposition, which its staves have to agree on.
fn switched_at(session: &Session) -> Vec<(usize, Option<Transpose>)> {
    let stated: Vec<Vec<_>> = session.score().parts[0]
        .staves
        .iter()
        .map(|staff| {
            let bars = staff.measures.iter().enumerate();
            bars.filter_map(|(at, bar)| Some((at, bar.attributes.switch.as_ref()?.transpose)))
                .collect()
        })
        .collect();
    assert!(stated.windows(2).all(|pair| pair[0] == pair[1]));
    stated[0].clone()
}

/// The concert key of each bar of every staff, counted round the circle of
/// fifths so that enharmonic keys are one.
fn sounding_keys(session: &Session) -> Vec<Vec<i8>> {
    session
        .score()
        .parts
        .iter()
        .flat_map(|part| {
            part.staves.iter().map(|staff| {
                let mut written = Key::C_MAJOR;
                let bars = staff.measures.iter().zip(part.transposes());
                bars.map(|(bar, by)| {
                    if let Some(key) = &bar.attributes.key {
                        written = key.clone();
                    }
                    let concert = by.unwrap_or_default().concert_key(&written);
                    concert.fifths().expect("no custom key here").rem_euclid(12)
                })
                .collect()
            })
        })
        .collect()
}

#[test]
fn divide_starts_afresh_at_a_switch() {
    let mut score = three_staves(|| {
        (1..=4)
            .map(|number| bar(number, (0..4).map(|_| c(value(QUARTER))).collect()))
            .collect()
    });
    switch(&mut score, 1, Some(B_FLAT));
    switch(&mut score, 3, None);
    let mut session = open(score, font_or_skip!());
    let sound = |session: &Session| -> Vec<(Id, String)> {
        starts(session)
            .into_iter()
            .map(|(id, _, key)| (id, key))
            .collect()
    };
    let heard = sound(&session);

    change(&mut session, 0, 0, metre(3, 4));

    // Each side is cut by itself, so the bar before a change comes out short.
    let notes = |bar: &Measure| {
        let held = events(bar, 1).iter();
        held.filter(|event| matches!(event, Event::Chord(_)))
            .count()
    };
    let cut: Vec<usize> = bars(&session, 0).iter().map(notes).collect();
    assert_eq!(cut, [3, 1, 3, 3, 2, 3, 1]);
    assert_eq!(switched_at(&session), [(2, Some(B_FLAT)), (5, None)]);
    assert_eq!(sounding_keys(&session), vec![vec![0; 7]; 3]);
    assert_eq!(sound(&session), heard);
}

#[test]
fn divide_keeps_a_switch_on_bars_without_a_note() {
    let font = font_or_skip!();
    let empty = |number| bar(number, vec![rest(Duration::Measure)]);

    // No note anywhere: the bars stay one for one.
    let mut score = three_staves(|| (1..=4).map(empty).collect());
    switch(&mut score, 2, Some(B_FLAT));
    let mut session = open(score, font);
    change(&mut session, 0, 0, metre(3, 4));
    assert_eq!(switched_at(&session), [(2, Some(B_FLAT))]);
    assert_eq!(sounding_keys(&session), vec![vec![0; 4]; 3]);

    // Music before the empty bars is filled out, but not up to a change.
    for (at, short) in [(1, true), (2, false)] {
        let mut score = three_staves(|| {
            let held = vec![c(value(WHOLE))];
            std::iter::once(bar(1, held))
                .chain((2..=4).map(empty))
                .collect()
        });
        switch(&mut score, at, Some(B_FLAT));
        let mut session = open(score, font_or_skip!());

        change(&mut session, 0, 0, metre(3, 4));

        // The whole note takes two bars of the new metre.
        assert_eq!(switched_at(&session), [(at + 1, Some(B_FLAT))], "{at}");
        assert_eq!(sounding_keys(&session), vec![vec![0; 5]; 3], "{at}");
        let lengths = bar_lengths(session.score());
        assert_eq!(lengths[1] < lengths[0], short, "{at}");
    }
}

#[test]
fn divide_keeps_a_style_only_where_every_old_bar_had_it() {
    let font = font_or_skip!();
    let mut held = wholes(3);
    for bar in &mut held[..2] {
        bar.style = Some(BarStyle::Slashes);
    }
    let mut session = open(score(vec![held]), font);

    change(&mut session, 0, 0, metre(3, 4));

    // The third new bar lies over a styled old bar and a plain one.
    let styles: Vec<_> = bars(&session, 0).iter().map(|bar| bar.style).collect();
    let slashes = Some(BarStyle::Slashes);
    assert_eq!(styles, [slashes, slashes, None, None]);
}
