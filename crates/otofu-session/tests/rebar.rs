//! A change of metre: how the music is divided again, what each moment keeps
//! and what one undo takes back.

use otofu_document::{Document, lint};
use otofu_engrave::EngraveOptions;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Articulation, BeamAction, Beats, Chord, Clef, ClefShape, Command, Direction,
    DirectionKind, Duration, Event, Fermata, FermataShape, Fingering, Grace, Hairpin, Id, Key,
    Lyric, LyricAlign, Measure, Note, NoteValue, Part, Pitch, Rest, Score, SourceBreak, Spanner,
    SpannerKind, Staff, Step, Syllabic, TimeSignature, TimeSymbol, TupletRatio, Voice,
};
use otofu_playback::{PPQ, perform};
use otofu_session::{BarAt, BarChange, BarEdit, BarRange, BarRefusal, Session};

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

fn metre(beats: u8, unit: u8) -> BarChange {
    BarChange::Time { beats, unit }
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// Changes the metre of bars `first..=last` and checks what every change has
/// to keep: one undo restores the score, a redo brings the change back, ids
/// are all named ahead and every bar keeps a place in the score's rules.
fn change(session: &mut Session, first: usize, last: usize, time: BarChange) -> BarEdit {
    let before = json(session);
    let edit = session
        .change_bars(&range(first, last), time)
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
        chord.articulations = vec![Articulation::Staccato];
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
    assert_eq!(head.articulations, before.articulations);
    assert_eq!(head.lyrics, before.lyrics);
    assert_eq!(head.graces, before.graces);
    assert_eq!(head.directions, before.directions);
    assert_eq!(head.notes[0].accidental, Some(Accidental::Sharp));
    assert_eq!(head.notes[0].fingering, before.notes[0].fingering);
    assert_eq!(head.fermata, None);
    assert!(tail.articulations.is_empty() && tail.lyrics.is_empty() && tail.graces.is_empty());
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
        session.change_bars(&range(0, 0), metre(6, 4)),
        Err(BarRefusal::Crosses { number: 8 })
    );
    assert_eq!(json(&session), before);

    // One that ends where a new bar does is kept whole.
    let held = written(&bars(&session, 0)[1], 1)[1..4].to_vec();
    change(&mut session, 0, 0, metre(7, 4));
    assert_eq!(written(&bars(&session, 0)[0], 1)[2..], held);
}

#[test]
fn divide_refuses_free_time() {
    let mut second = bar(2, vec![c(value(WHOLE))]);
    second.attributes.time = Some(TimeSignature::Free);
    let fixture = score(vec![vec![bar(1, vec![c(value(WHOLE))]), second]]);
    let mut session = open(fixture, font_or_skip!());

    assert_eq!(
        session.change_bars(&range(1, 1), metre(3, 4)),
        Err(BarRefusal::FreeTime)
    );
    assert_eq!(
        session.change_bars(&range(0, 1), metre(3, 4)),
        Err(BarRefusal::FreeTime)
    );
    // The bars before it end where it begins.
    change(&mut session, 0, 0, metre(2, 4));
    assert_eq!(
        bars(&session, 0)[2].attributes.time,
        Some(TimeSignature::Free)
    );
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

    let edit = session.change_bars(&one, metre(2, 4)).expect("plain bars");
    assert_eq!(edit.select, Some(one));

    // Selected from the right, the corners stay the way round they were.
    let back = BarRange {
        from: lower(1),
        to: lower(0),
        stack: true,
    };
    let edit = session.change_bars(&back, metre(2, 4)).expect("plain bars");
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
        measures[2].source_break = Some(SourceBreak::Page);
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
    assert_eq!(measures[2].source_break, Some(SourceBreak::Page));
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

    // Two whole notes: bars of six eighths, then what is left of the second.
    let whole = || bar(1, vec![c(value(WHOLE))]);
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
            .change_bars(&range(at, at), metre(4, 4))
            .expect("the bars should take it");
        assert!(edit.commands.is_empty(), "{:?}", edit.commands);
    }

    // And it takes off a change, back to the symbol.
    change(&mut session, 1, 1, metre(2, 4));
    assert_ne!(json(&session), before);
    change(&mut session, 1, 1, metre(4, 4));
    assert!(
        bars(&session, 0)[1..]
            .iter()
            .all(|bar| bar.attributes.time.is_none())
    );
    assert_eq!(bars(&session, 0)[0].attributes.time, Some(common));
}

#[test]
fn divide_needs_a_unit_a_note_can_have() {
    let font = font_or_skip!();
    let session = open(score(vec![vec![bar(1, vec![c(value(WHOLE))])]]), font);
    for unit in [0, 3] {
        let edit = session
            .change_bars(&range(0, 0), metre(4, unit))
            .expect("nothing is asked for");
        assert!(edit.commands.is_empty());
    }
}
