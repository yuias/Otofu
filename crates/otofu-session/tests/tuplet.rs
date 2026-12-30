//! Making a tuplet, taking it off and changing its ratio.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_engrave::place::Spot;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    BeamAction, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind, Duration, Event,
    Fermata, FermataShape, Id, Key, Lyric, LyricAlign, NoteValue, Pitch, Rest, Score, Spanner,
    SpannerKind, Step, Syllabic, TREMOLO_PAIR_RATIO, TimeSignature, Tremolo, TupletNumber,
    TupletRatio, TupletStyle, Voice,
};
use otofu_session::{
    Caret, Entry, EntryMode, KeyEntry, KeyEvent, Pressed, RhythmRefusal, Session, With,
};
use std::collections::BTreeMap;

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

fn opened(score: Score) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font().expect("checked by the caller"),
        Box::new(NominalText),
    )
}

fn scored_in(time: TimeSignature, bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        key: Key::C_MAJOR,
        time,
        measures: bars.len().max(1) as u32,
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

fn scored(bars: Vec<Vec<Event>>) -> Score {
    scored_in(TimeSignature::new(4, 4), bars)
}

fn written(step: Step, duration: Duration) -> Event {
    Event::Chord(Chord::single(Pitch::new(step, 0, 4), duration))
}

fn note(step: Step, value: NoteValue) -> Event {
    written(step, Duration::new(value))
}

fn rest(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

const TRIPLET: TupletRatio = TupletRatio::new(3, 2);

/// `members` as one tuplet of `ratio`, flagged at its two ends.
fn tupled(ratio: TupletRatio, mut members: Vec<Event>) -> Vec<Event> {
    for event in &mut members {
        let duration = event.duration().with_tuplet(ratio);
        match event {
            Event::Chord(chord) => chord.duration = duration,
            Event::Rest(rest) => rest.duration = duration,
        }
    }
    match members.first_mut() {
        Some(Event::Chord(chord)) => chord.tuplet_start = true,
        Some(Event::Rest(rest)) => rest.tuplet_start = true,
        None => {}
    }
    match members.last_mut() {
        Some(Event::Chord(chord)) => chord.tuplet_stop = true,
        Some(Event::Rest(rest)) => rest.tuplet_stop = true,
        None => {}
    }
    members
}

fn joined(parts: Vec<Vec<Event>>) -> Vec<Event> {
    parts.into_iter().flatten().collect()
}

fn events(session: &Session, measure: usize) -> &[Event] {
    &session.score().parts[0].staves[0].measures[measure].voices[0].events
}

fn ids(session: &Session, measure: usize, indices: &[usize]) -> Vec<Id> {
    indices
        .iter()
        .map(|&index| events(session, measure)[index].id())
        .collect()
}

fn denominator(value: NoteValue) -> String {
    let length = value.whole_notes();
    assert_eq!(
        *length.numer(),
        1,
        "no test writes longer than a whole note"
    );
    length.denom().to_string()
}

/// A bar's first voice as `[C8/3:2 r8/3:2 r8/3:2] r4 r2`, brackets for the
/// flags of a tuplet.
fn shown(session: &Session, measure: usize) -> String {
    events(session, measure)
        .iter()
        .map(|event| {
            let (name, start, stop) = match event {
                Event::Chord(chord) => (
                    format!("{:?}", chord.notes[0].pitch().expect("pitched").step),
                    chord.tuplet_start,
                    chord.tuplet_stop,
                ),
                Event::Rest(rest) => ("r".to_owned(), rest.tuplet_start, rest.tuplet_stop),
            };
            let length = match event.duration() {
                Duration::Written {
                    value,
                    dots,
                    tuplet,
                } => format!(
                    "{}{}{}",
                    denominator(value),
                    ".".repeat(dots.into()),
                    tuplet.map_or(String::new(), |ratio| format!(
                        "/{}:{}",
                        ratio.actual, ratio.normal
                    ))
                ),
                other => format!("{other:?}"),
            };
            format!(
                "{}{name}{length}{}",
                if start { "[" } else { "" },
                if stop { "]" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats::new(numerator, denominator)
}

/// Part, staff, bar and voice number.
type Place = (usize, usize, usize, u8);

/// Whether the bar is in free time, what its metre holds and how long the
/// voice runs.
type Length = (bool, Beats, Beats);

fn bar_lengths(score: &Score) -> BTreeMap<Place, Length> {
    let mut lengths = BTreeMap::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let mut time = TimeSignature::new(4, 4);
            for (bar, measure) in held.measures.iter().enumerate() {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    lengths.insert(
                        (part, staff, bar, voice.number),
                        (
                            matches!(time, TimeSignature::Free),
                            time.measure_length(),
                            voice.length(&time),
                        ),
                    );
                }
            }
        }
    }
    lengths
}

/// The span of each tuplet by part, staff and voice number, in score order,
/// asserting that the flags stand at its two ends. One imported without flags
/// has none to assert.
type Spans = BTreeMap<(usize, usize, u8), Vec<Beats>>;

fn tuplet_spans(score: &Score) -> Spans {
    let mut spans = Spans::new();
    for (part, held) in score.parts.iter().enumerate() {
        for (staff, held) in held.staves.iter().enumerate() {
            let mut time = TimeSignature::new(4, 4);
            for measure in &held.measures {
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                for voice in &measure.voices {
                    let mut open: Option<Beats> = None;
                    for event in &voice.events {
                        let (start, stop) = match event {
                            Event::Chord(chord) => (chord.tuplet_start, chord.tuplet_stop),
                            Event::Rest(rest) => (rest.tuplet_start, rest.tuplet_stop),
                        };
                        if start {
                            assert_eq!(open, None, "a tuplet starts inside another");
                            open = Some(Beats::default());
                        }
                        let Some(span) = &mut open else {
                            assert!(!stop, "a tuplet stops without a start");
                            continue;
                        };
                        assert!(event.duration().tuplet().is_some(), "a tuplet is cut");
                        *span += event.whole_notes(&time);
                        if stop {
                            spans
                                .entry((part, staff, voice.number))
                                .or_default()
                                .extend(open.take());
                        }
                    }
                    assert_eq!(open, None, "a tuplet is left open");
                }
            }
        }
    }
    spans
}

/// The spans of the first voice of the first staff.
fn spans(spans: &[Beats]) -> Spans {
    spans
        .iter()
        .map(|_| ((0, 0, 1), spans.to_vec()))
        .take(1)
        .collect()
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score")
}

/// Runs `edit` and holds it to what an edit must keep: each bar as long as it
/// was or filled to its metre, the tuplets then `expected` and no others, no
/// rest without a written value, and one undo to take it back.
fn keeping<T>(session: &mut Session, expected: Spans, edit: impl FnOnce(&mut Session) -> T) -> T {
    let (before, lengths) = (json(session), bar_lengths(session.score()));

    let answer = edit(session);

    let after = bar_lengths(session.score());
    for (place, &(free, metre, length)) in &after {
        let held = lengths.get(place).map(|&(_, _, length)| length);
        assert!(
            free || length == metre || held == Some(length),
            "{place:?} runs {length}, not {held:?} or {metre}"
        );
    }
    assert!(lengths.keys().all(|place| after.contains_key(place)));
    assert_eq!(tuplet_spans(session.score()), expected);
    assert!(!json(session).contains("Exact"), "{}", json(session));

    let edited = json(session);
    session.undo().expect("one step to undo");
    assert_eq!(json(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(json(session), edited);
    answer
}

/// [`keeping`], of a change not yet applied.
fn kept(
    session: &mut Session,
    expected: Spans,
    change: Result<Vec<otofu_model::Command>, RhythmRefusal>,
) {
    let commands = change.expect("there is room");
    keeping(session, expected, |session| {
        session.apply(commands).expect("the edit applies");
    });
}

const MODES: [Option<EntryMode>; 3] = [Some(EntryMode::Insert), Some(EntryMode::Overwrite), None];

fn make(
    session: &mut Session,
    measure: usize,
    indices: &[usize],
    entering: Option<EntryMode>,
    span: Beats,
) {
    let held = ids(session, measure, indices);
    let change = session.make_tuplet(&held, TRIPLET, entering);
    let mut expected = tuplet_spans(session.score());
    expected.entry((0, 0, 1)).or_default().push(span);
    kept(session, expected, change);
}

fn tie(score: &mut Score, from: (usize, usize), to: (usize, usize)) {
    let note = |(measure, index): (usize, usize)| {
        let events = &score.parts[0].staves[0].measures[measure].voices[0].events;
        events[index].ids()[1]
    };
    let spanner = Spanner::new(SpannerKind::Tie, note(from), note(to));
    score.parts[0].spanners.push(spanner);
    score.assign_ids();
}

fn ties(session: &Session) -> usize {
    session.score().parts[0]
        .spanners
        .iter()
        .filter(|spanner| spanner.kind == SpannerKind::Tie)
        .count()
}

#[test]
fn make_starts_a_triplet_over_two_values() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let score = scored(vec![vec![
        note(Step::C, Eighth),
        rest(Eighth),
        rest(Quarter),
        rest(Half),
    ]]);
    for entering in MODES {
        let mut session = opened(score.clone());
        let chord = events(&session, 0)[0].id();
        // A front end holds the note, not its chord.
        let held = [events(&session, 0)[0].ids()[1]];

        let change = session.make_tuplet(&held, TRIPLET, entering);
        kept(&mut session, spans(&[beats(1, 4)]), change);

        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 r8/3:2 r8/3:2] r4 r2",
            "{entering:?}"
        );
        assert_eq!(events(&session, 0)[0].id(), chord);
    }
}

#[test]
fn make_joins_three_equal_notes() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half};
    let mut notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    for (event, beam) in notes.iter_mut().zip([BeamAction::Begin, BeamAction::End]) {
        if let Event::Chord(chord) = event {
            chord.beams = vec![beam];
        }
    }
    let score = scored(vec![joined(vec![
        notes.to_vec(),
        vec![rest(Eighth), rest(Half)],
    ])]);
    for entering in MODES {
        let mut session = opened(score.clone());

        make(&mut session, 0, &[2, 0, 1], entering, beats(1, 4));

        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 D8/3:2 E8/3:2] r4 r2",
            "{entering:?}"
        );
        assert!(
            events(&session, 0)
                .iter()
                .all(|event| !matches!(event, Event::Chord(chord) if !chord.beams.is_empty()))
        );
    }

    // Two of them leave a place, and nothing outside moves.
    let mut session = opened(score);
    make(
        &mut session,
        0,
        &[0, 1],
        Some(EntryMode::Insert),
        beats(1, 4),
    );
    assert_eq!(shown(&session, 0), "[C8/3:2 D8/3:2 r8/3:2] E8 r8 r2");
}

#[test]
fn make_pushes_across_the_barline_in_insert() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter, Whole};
    let insert = Some(EntryMode::Insert);

    let mut session = opened(scored(vec![
        vec![
            rest(Half),
            rest(Quarter),
            note(Step::C, Eighth),
            note(Step::D, Eighth),
        ],
        vec![note(Step::E, Quarter), rest(Quarter), rest(Half)],
    ]));
    let moved = events(&session, 0)[3].id();
    make(&mut session, 0, &[2], insert, beats(1, 4));
    assert_eq!(shown(&session, 0), "r2 r4 [C8/3:2 r8/3:2 r8/3:2]");
    assert_eq!(shown(&session, 1), "D8 E4 r8 r2");
    assert_eq!(events(&session, 1)[0].id(), moved);

    // A note the push puts over the barline is tied across it.
    let dotted = written(Step::D, Duration::dotted(Quarter, 1));
    let mut session = opened(scored(vec![
        vec![rest(Half), note(Step::C, Eighth), dotted],
        vec![rest(Whole)],
    ]));
    make(&mut session, 0, &[1], insert, beats(1, 4));
    assert_eq!(shown(&session, 0), "r2 [C8/3:2 r8/3:2 r8/3:2] D4");
    assert_eq!(shown(&session, 1), "D8 r8 r4 r2");
    assert_eq!(ties(&session), 1);

    // Past the last bar of the score, one is appended.
    let mut session = opened(scored(vec![vec![
        rest(Half),
        rest(Quarter),
        note(Step::C, Eighth),
        note(Step::D, Eighth),
    ]]));
    make(&mut session, 0, &[2], insert, beats(1, 4));
    assert_eq!(session.score().parts[0].staves[0].measures.len(), 2);
    assert_eq!(shown(&session, 1), "D8 r8 r4 r2");

    // A tuplet right after the note is moved whole.
    let mut session = opened(scored(vec![joined(vec![
        vec![note(Step::C, Eighth)],
        tupled(
            TRIPLET,
            vec![note(Step::D, Eighth), rest(Eighth), rest(Eighth)],
        ),
        vec![rest(Eighth), rest(Half)],
    ])]));
    let held = ids(&session, 0, &[0]);
    let change = session.make_tuplet(&held, TRIPLET, insert);
    kept(&mut session, spans(&[beats(1, 4), beats(1, 4)]), change);
    assert_eq!(
        shown(&session, 0),
        "[C8/3:2 r8/3:2 r8/3:2] [D8/3:2 r8/3:2 r8/3:2] r2"
    );
}

#[test]
fn make_replaces_what_follows_in_overwrite() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let overwrite = Some(EntryMode::Overwrite);

    let mut session = opened(scored(vec![vec![
        note(Step::C, Eighth),
        note(Step::D, Quarter),
        note(Step::E, Eighth),
        rest(Half),
    ]]));
    make(&mut session, 0, &[0], overwrite, beats(1, 4));
    assert_eq!(shown(&session, 0), "[C8/3:2 r8/3:2 r8/3:2] r8 E8 r2");

    // A tuplet is not written over.
    let session = opened(scored(vec![joined(vec![
        vec![note(Step::C, Eighth)],
        tupled(
            TRIPLET,
            vec![note(Step::D, Eighth), rest(Eighth), rest(Eighth)],
        ),
        vec![rest(Half), rest(Eighth)],
    ])]));
    let held = ids(&session, 0, &[0]);
    assert_eq!(
        session.make_tuplet(&held, TRIPLET, overwrite),
        Err(RhythmRefusal::NoRoom)
    );
}

/// The silence a tuplet takes may say something, which stays at its moment on
/// a rest of the tuplet.
#[test]
fn make_keeps_what_the_replaced_rest_said() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut after = rest(Eighth);
    after.directions_mut().push(dynamic("p"));
    *after.fermata_mut() = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    *after.clef_change_mut() = Some(Clef::BASS);
    let score = scored(vec![vec![
        note(Step::C, Eighth),
        after,
        rest(Quarter),
        rest(Half),
    ]]);
    for entering in [Some(EntryMode::Insert), Some(EntryMode::Overwrite)] {
        let mut session = opened(score.clone());

        make(&mut session, 0, &[0], entering, beats(1, 4));

        let members = &events(&session, 0)[1..3];
        let said: Vec<&Direction> = events(&session, 0)
            .iter()
            .flat_map(|event| event.directions())
            .collect();
        assert_eq!(said.len(), 1, "{entering:?}");
        let fermatas = events(&session, 0)
            .iter()
            .filter(|event| event.fermata().is_some())
            .count();
        let clefs = events(&session, 0)
            .iter()
            .filter(|event| event.clef_change() == Some(Clef::BASS))
            .count();
        assert_eq!((fermatas, clefs), (1, 1), "{entering:?}");
        // Overwrite took the rest away; insert moved it, with what it carries
        // that is not a direction.
        if entering == Some(EntryMode::Overwrite) {
            assert_eq!(members[0].directions().len(), 1);
            assert_eq!(members[0].directions()[0].offset, beats(1, 24));
            assert!(members[0].fermata().is_some());
        }
    }
}

fn dynamic(text: &str) -> Direction {
    Direction {
        kind: DirectionKind::Dynamic(text.to_owned()),
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

#[test]
fn make_without_entering_stops_at_the_barline() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};

    // The rests after it in the bar give up the room.
    let mut session = opened(scored(vec![vec![
        note(Step::C, Quarter),
        note(Step::D, Quarter),
        rest(Half),
    ]]));
    make(&mut session, 0, &[0], None, beats(1, 2));
    assert_eq!(shown(&session, 0), "[C4/3:2 r4/3:2 r4/3:2] D4 r4");

    // Rests before it do not, and no other bar does.
    for bar in [
        vec![
            rest(Half),
            rest(Quarter),
            note(Step::C, Eighth),
            note(Step::D, Eighth),
        ],
        [Step::C, Step::D, Step::E, Step::F]
            .map(|step| note(step, Quarter))
            .to_vec(),
    ] {
        let session = opened(scored(vec![bar, Vec::new()]));
        let held = ids(&session, 0, &[2]);
        assert_eq!(
            session.make_tuplet(&held, TRIPLET, None),
            Err(RhythmRefusal::NoRoom)
        );
    }
}

#[test]
fn make_across_a_barline_is_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let session = opened(scored(vec![
        vec![
            rest(Half),
            rest(Quarter),
            rest(Eighth),
            note(Step::C, Eighth),
        ],
        vec![
            note(Step::D, Eighth),
            rest(Eighth),
            rest(Quarter),
            rest(Half),
        ],
    ]));
    let held = [ids(&session, 0, &[3]), ids(&session, 1, &[0])].concat();
    assert_eq!(
        session.make_tuplet(&held, TRIPLET, None),
        Err(RhythmRefusal::NotATuplet)
    );

    // Nor may the room a tuplet needs lie past the barline, wholly or partly,
    // whether there is a bar there or one would be appended.
    let alone = opened(scored(vec![vec![
        rest(Half),
        rest(Quarter),
        rest(Eighth),
        note(Step::C, Eighth),
    ]]));
    for entering in MODES {
        assert_eq!(
            alone.make_tuplet(&ids(&alone, 0, &[3]), TRIPLET, entering),
            Err(RhythmRefusal::NoRoom),
            "{entering:?}"
        );
    }
    let last = ids(&session, 0, &[3]);
    for entering in MODES {
        assert_eq!(
            session.make_tuplet(&last, TRIPLET, entering),
            Err(RhythmRefusal::NoRoom),
            "{entering:?}"
        );
    }
    let session = opened(scored(vec![
        vec![rest(Half), note(Step::C, Quarter), rest(Quarter)],
        Vec::new(),
    ]));
    let held = ids(&session, 0, &[1]);
    for entering in MODES {
        assert_eq!(
            session.make_tuplet(&held, TupletRatio::new(5, 4), entering),
            Err(RhythmRefusal::NoRoom),
            "{entering:?}"
        );
    }
}

#[test]
fn make_from_dotted_or_mixed_values_is_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let mut hidden = Rest::spacer(Duration::new(Eighth));
    hidden.id = Id::UNASSIGNED;
    let mut score = scored(vec![
        vec![
            written(Step::C, Duration::dotted(Quarter, 1)),
            note(Step::D, Eighth),
            note(Step::E, Eighth),
            note(Step::F, Eighth),
            note(Step::G, Eighth),
        ],
        joined(vec![
            tupled(
                TRIPLET,
                vec![note(Step::C, Eighth), rest(Eighth), rest(Eighth)],
            ),
            vec![Event::Rest(hidden), rest(Eighth)],
        ]),
        vec![Event::Rest(Rest::new(Duration::Measure))],
    ]);
    score.parts[0].staves[0].measures[0].voices.push(Voice {
        number: 2,
        events: vec![note(Step::C, Eighth)],
    });
    score.assign_ids();
    let session = opened(score);
    let second = session.score().parts[0].staves[0].measures[0].voices[1].events[0].id();

    let refused = [
        ("dotted", ids(&session, 0, &[0])),
        ("mixed", ids(&session, 0, &[0, 1])),
        ("apart", ids(&session, 0, &[1, 3])),
        (
            "two voices",
            [ids(&session, 0, &[1]), vec![second]].concat(),
        ),
        ("too many", ids(&session, 0, &[1, 2, 3, 4])),
        ("a member", ids(&session, 1, &[1])),
        ("a spacer", ids(&session, 1, &[3])),
        ("a whole-bar rest", ids(&session, 2, &[0])),
    ];
    for (case, held) in refused {
        assert_eq!(
            session.make_tuplet(&held, TRIPLET, Some(EntryMode::Overwrite)),
            Err(RhythmRefusal::NotATuplet),
            "{case}"
        );
    }

    let held = ids(&session, 0, &[1]);
    for (actual, normal) in [(1, 2), (17, 2), (3, 1)] {
        assert_eq!(
            session.make_tuplet(&held, TupletRatio::new(actual, normal), None),
            Err(RhythmRefusal::NotATuplet)
        );
    }
    assert_eq!(
        session.make_tuplet(&held, TupletRatio::new(3, 3), None),
        Ok(Vec::new())
    );
    assert_eq!(session.make_tuplet(&[], TRIPLET, None), Ok(Vec::new()));

    let paired = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(3));
    let session = opened(scored(vec![vec![
        Event::Chord(first),
        written(Step::E, paired),
        rest(NoteValue::Half),
    ]]));
    let held = ids(&session, 0, &[0]);
    assert_eq!(
        session.make_tuplet(&held, TRIPLET, None),
        Err(RhythmRefusal::NotATuplet)
    );
}

#[test]
fn make_starts_on_a_rest() {
    let _font = font_or_skip!();
    let mut session = opened(scored(vec![Vec::new()]));
    let mut keys = KeyEntry::default();
    keys.start(&session, &[], None, 0);
    let with = With {
        value: NoteValue::Eighth,
        voice: None,
        mode: EntryMode::Overwrite,
    };
    let Ok(Pressed::Entered(entry)) = keys.rest(&mut session, with) else {
        panic!("the rest goes in");
    };
    let before = shown(&session, 0);

    let change = session.make_tuplet(&entry.entered, TRIPLET, Some(with.mode));
    kept(&mut session, spans(&[beats(1, 4)]), change);
    assert_eq!(shown(&session, 0), "[r8/3:2 r8/3:2 r8/3:2] r4 r2");

    // The rest keeps its value, as a note would.
    let change = session.take_tuplet(&entry.entered);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), before);
}

#[test]
fn make_keeps_slurs_lyrics_and_dynamics() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut sung = note(Step::C, Eighth);
    if let Event::Chord(chord) = &mut sung {
        chord.lyrics = vec![Lyric {
            number: 1,
            text: "la".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Center,
        }];
    }
    sung.directions_mut().push(dynamic("mf"));
    *sung.fermata_mut() = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    let mut score = scored(vec![vec![
        sung,
        rest(Eighth),
        note(Step::D, Quarter),
        rest(Half),
    ]]);
    let note_at = |score: &Score, index: usize| {
        score.parts[0].staves[0].measures[0].voices[0].events[index].id()
    };
    let slur = Spanner::new(SpannerKind::Slur, note_at(&score, 0), note_at(&score, 2));
    score.parts[0].spanners.push(slur);
    score.assign_ids();

    for entering in MODES {
        let mut session = opened(score.clone());
        let before = events(&session, 0)[0].clone();

        make(&mut session, 0, &[0], entering, beats(1, 4));

        let (Event::Chord(before), Event::Chord(after)) = (&before, &events(&session, 0)[0]) else {
            panic!("the note stays a chord");
        };
        assert_eq!(after.lyrics, before.lyrics);
        assert_eq!(after.directions, before.directions);
        assert_eq!(after.fermata, before.fermata);
        assert_eq!(session.score().parts[0].spanners.len(), 1, "{entering:?}");
    }
}

#[test]
fn make_drops_a_tie_into_what_followed() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut score = scored(vec![vec![
        note(Step::C, Eighth),
        note(Step::C, Eighth),
        rest(Quarter),
        rest(Half),
    ]]);
    tie(&mut score, (0, 0), (0, 1));
    for entering in MODES {
        let mut session = opened(score.clone());

        make(&mut session, 0, &[0], entering, beats(1, 4));

        assert_eq!(ties(&session), 0, "{entering:?}");
    }
    // Between two that are held, it stays.
    let mut session = opened(score);
    make(&mut session, 0, &[0, 1], None, beats(1, 4));
    assert_eq!(ties(&session), 1);

    // So does one into the first from the bar before.
    let mut score = scored(vec![
        vec![
            rest(Half),
            rest(Quarter),
            rest(Eighth),
            note(Step::C, Eighth),
        ],
        vec![
            note(Step::C, Eighth),
            rest(Eighth),
            rest(Quarter),
            rest(Half),
        ],
    ]);
    tie(&mut score, (0, 3), (1, 0));
    for entering in MODES {
        let mut session = opened(score.clone());

        make(&mut session, 1, &[0], entering, beats(1, 4));

        assert_eq!(ties(&session), 1, "{entering:?}");
    }
}

#[test]
fn make_five_in_the_space_of_four() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let score = scored(vec![vec![
        note(Step::C, Eighth),
        rest(Eighth),
        rest(Quarter),
        rest(Half),
    ]]);
    for entering in MODES {
        let mut session = opened(score.clone());
        let held = ids(&session, 0, &[0]);

        let change = session.make_tuplet(&held, TupletRatio::new(5, 4), entering);
        kept(&mut session, spans(&[beats(1, 2)]), change);

        assert_eq!(
            shown(&session, 0),
            "[C8/5:4 r8/5:4 r8/5:4 r8/5:4 r8/5:4] r2",
            "{entering:?}"
        );
    }
}

#[test]
fn make_two_in_the_space_of_three() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let score = scored(vec![vec![
        note(Step::C, Eighth),
        rest(Eighth),
        rest(Quarter),
        rest(Half),
    ]]);
    for entering in MODES {
        let mut session = opened(score.clone());
        let held = ids(&session, 0, &[0]);

        let change = session.make_tuplet(&held, TupletRatio::new(2, 3), entering);
        kept(&mut session, spans(&[beats(3, 8)]), change);

        assert_eq!(shown(&session, 0), "[C8/2:3 r8/2:3] r8 r2", "{entering:?}");
    }
}

#[test]
fn make_in_free_time_grows_the_bar() {
    let _font = font_or_skip!();
    use NoteValue::Eighth;
    let mut notes = [note(Step::C, Eighth), note(Step::D, Eighth)];
    for (event, beam) in notes.iter_mut().zip([BeamAction::Begin, BeamAction::End]) {
        if let Event::Chord(chord) = event {
            chord.beams = vec![beam];
        }
    }
    let score = scored_in(TimeSignature::Free, vec![notes.to_vec()]);
    for entering in MODES {
        let mut session = opened(score.clone());

        make(&mut session, 0, &[0], entering, beats(1, 4));

        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 r8/3:2 r8/3:2] D8",
            "{entering:?}"
        );
        // The written group runs on over the rests the tuplet puts inside it.
        let markers: Vec<Vec<BeamAction>> = events(&session, 0)
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.beams.clone()),
                Event::Rest(_) => None,
            })
            .collect();
        assert_eq!(markers, [[BeamAction::Begin], [BeamAction::End]]);
    }
}

#[test]
fn make_leaves_the_caret_at_the_next_place() {
    let _font = font_or_skip!();
    for mode in [EntryMode::Insert, EntryMode::Overwrite] {
        let mut session = opened(scored(vec![Vec::new(), Vec::new()]));
        let mut keys = KeyEntry::default();
        keys.start(&session, &[], None, 0);
        let with = With {
            value: NoteValue::Eighth,
            voice: None,
            mode,
        };
        let pressed = keys.key(&mut session, KeyEvent::Down(60), true, with);
        let Ok(Pressed::Entered(entry)) = pressed else {
            panic!("the note goes in");
        };

        let change = session.make_tuplet(&entry.entered, TRIPLET, Some(mode));
        kept(&mut session, spans(&[beats(1, 4)]), change);
        keys.entered(&session, &entry.entered);

        let caret = keys.caret(&session, None).expect("entry has started");
        assert_eq!((caret.measure, caret.onset), (0, beats(1, 12)), "{mode:?}");
    }
}

#[test]
fn take_right_after_make_gives_the_bar_back() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let bars = [
        vec![
            note(Step::C, Eighth),
            rest(Eighth),
            rest(Quarter),
            rest(Half),
        ],
        vec![note(Step::C, Quarter), rest(Quarter), rest(Half)],
    ];
    for (bar, span) in bars.into_iter().zip([beats(1, 4), beats(1, 2)]) {
        let score = scored(vec![bar]);
        for entering in MODES {
            let mut session = opened(score.clone());
            let before = shown(&session, 0);
            let held = ids(&session, 0, &[0]);
            make(&mut session, 0, &[0], entering, span);

            let change = session.take_tuplet(&held);
            kept(&mut session, Spans::new(), change);

            assert_eq!(shown(&session, 0), before, "{entering:?}");
        }
    }
}

#[test]
fn take_keeps_written_values() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};

    let mut session = opened(scored(vec![joined(vec![
        tupled(
            TRIPLET,
            [Step::C, Step::D, Step::E]
                .map(|step| note(step, Eighth))
                .to_vec(),
        ),
        vec![note(Step::F, Quarter), rest(Half)],
    ])]));
    let held = ids(&session, 0, &[1]);
    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), "C8 D8 E8 F4 r8 r4");

    // A rest between the notes keeps its value; one after them that says
    // something stays as well.
    let mut said = rest(Eighth);
    said.directions_mut().push(dynamic("p"));
    let five = TupletRatio::new(5, 4);
    let mut session = opened(scored(vec![joined(vec![
        tupled(
            five,
            vec![
                note(Step::C, Eighth),
                rest(Eighth),
                note(Step::E, Eighth),
                said,
                rest(Eighth),
            ],
        ),
        vec![rest(Half)],
    ])]));
    let held = ids(&session, 0, &[0]);
    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), "C8 r8 E8 r8 r2");
    assert_eq!(events(&session, 0)[3].directions().len(), 1);

    // A tuplet longer than its notes plain gives time back.
    let two = TupletRatio::new(2, 3);
    let mut session = opened(scored_in(
        TimeSignature::new(6, 8),
        vec![joined(vec![
            tupled(two, vec![note(Step::C, Eighth), note(Step::D, Eighth)]),
            vec![note(Step::E, Quarter), rest(Eighth)],
        ])],
    ));
    let held = ids(&session, 0, &[0]);
    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), "C8 D8 E4 r4");
}

#[test]
fn take_without_room_is_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    let session = opened(scored(vec![
        joined(vec![
            tupled(TRIPLET, notes.to_vec()),
            [Step::F, Step::G, Step::A]
                .map(|step| note(step, Quarter))
                .to_vec(),
        ]),
        vec![note(Step::C, Quarter)],
    ]));
    let held = ids(&session, 0, &[0]);
    assert_eq!(session.take_tuplet(&held), Err(RhythmRefusal::NoRoom));
    for held in [ids(&session, 1, &[0]), ids(&session, 0, &[0, 3])] {
        assert_eq!(session.take_tuplet(&held), Err(RhythmRefusal::NotATuplet));
    }
    assert_eq!(session.take_tuplet(&[]), Ok(Vec::new()));

    let mut flagged = note(Step::C, Quarter);
    if let Event::Chord(chord) = &mut flagged {
        chord.tuplet_start = true;
        chord.tuplet_stop = true;
    }
    let session = opened(scored(vec![vec![flagged]]));
    let held = ids(&session, 0, &[0]);
    assert_eq!(
        session.take_tuplet(&held),
        Err(RhythmRefusal::NoRoomInTuplet)
    );
}

/// `9` takes a tuplet off where this is ticked, so the two have to agree.
#[test]
fn take_is_offered_where_every_held_event_is_in_a_tuplet() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let paired = Duration::new(Quarter).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(3));
    let notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    let session = opened(scored(vec![joined(vec![
        tupled(TRIPLET, notes.to_vec()),
        vec![Event::Chord(first), written(Step::E, paired), rest(Half)],
    ])]));

    let offered = |held: &[usize]| session.marked(&ids(&session, 0, held)).tuplet;
    assert!(offered(&[0]) && offered(&[2, 1, 0]));
    assert!(!offered(&[]) && !offered(&[3]) && !offered(&[0, 5]));
    for held in [vec![3], vec![0, 5]] {
        let held = ids(&session, 0, &held);
        assert_eq!(session.take_tuplet(&held), Err(RhythmRefusal::NotATuplet));
    }
}

#[test]
fn take_two_tuplets_at_once() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half};
    let triplet = |steps: [Step; 3]| tupled(TRIPLET, steps.map(|step| note(step, Eighth)).to_vec());
    let mut session = opened(scored(vec![
        joined(vec![
            triplet([Step::C, Step::D, Step::E]),
            triplet([Step::F, Step::G, Step::A]),
            vec![rest(Half)],
        ]),
        joined(vec![
            tupled(
                TRIPLET,
                vec![note(Step::C, Eighth), rest(Eighth), rest(Eighth)],
            ),
            vec![note(Step::D, Eighth), rest(Eighth), rest(Half)],
        ]),
    ]));
    let held = [ids(&session, 0, &[4, 1]), ids(&session, 1, &[2])].concat();

    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);

    assert_eq!(shown(&session, 0), "C8 D8 E8 F8 G8 A8 r4");
    assert_eq!(shown(&session, 1), "C8 r8 D8 r8 r2");
}

#[test]
fn take_in_free_time() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let free = |bar| opened(scored_in(TimeSignature::Free, vec![bar]));

    // The bar grows by what the notes need.
    let notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    let mut session = free(joined(vec![
        tupled(TRIPLET, notes.to_vec()),
        vec![note(Step::F, Quarter), rest(Quarter)],
    ]));
    let held = ids(&session, 0, &[0]);
    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), "C8 D8 E8 F4 r4");

    // The rests after the last note fill what is left of the span, and
    // nothing past the tuplet gives any.
    let mut session = free(joined(vec![
        tupled(
            TRIPLET,
            vec![note(Step::C, Eighth), rest(Eighth), rest(Eighth)],
        ),
        vec![rest(Quarter), note(Step::F, Quarter)],
    ]));
    let held = ids(&session, 0, &[0]);
    let change = session.take_tuplet(&held);
    kept(&mut session, Spans::new(), change);
    assert_eq!(shown(&session, 0), "C8 r8 r4 F4");
}

fn with(value: NoteValue, mode: EntryMode) -> With {
    With {
        value,
        voice: None,
        mode,
    }
}

const ENTRY_MODES: [EntryMode; 2] = [EntryMode::Insert, EntryMode::Overwrite];

/// Keys that have started with nothing selected, so at the first bar.
fn started(session: &Session) -> KeyEntry {
    let mut keys = KeyEntry::default();
    keys.start(session, &[], None, 0);
    keys
}

/// A caret at `onset` of the first bar.
fn standing(onset: Beats) -> Caret {
    Caret {
        part: 0,
        staff: 0,
        measure: 0,
        onset,
    }
}

/// Presses a key, which stays down.
fn down(
    session: &mut Session,
    keys: &mut KeyEntry,
    key: u8,
    with: With,
) -> otofu_session::KeyedEntry {
    let expected = tuplet_spans(session.score());
    let pressed = keeping(session, expected, |session| {
        keys.key(session, KeyEvent::Down(key), true, with)
    });
    match pressed {
        Ok(Pressed::Entered(entry)) => entry,
        other => panic!("key {key} is not entered: {other:?}"),
    }
}

fn tap(session: &mut Session, keys: &mut KeyEntry, key: u8, with: With) {
    down(session, keys, key, with);
    keys.key(session, KeyEvent::Up(key), true, with)
        .expect("a release");
}

/// A spot in the first bar, `across` of the way from `before` to `after`.
fn spot(before: Beats, after: Beats, across: f32) -> Spot {
    Spot {
        part: 0,
        staff: 0,
        measure: 0,
        position: 4,
        before,
        after,
        across,
    }
}

/// A spot `fraction` of the way through a first quarter.
fn in_first_quarter(fraction: f32) -> Spot {
    spot(beats(0, 1), beats(1, 4), fraction)
}

fn entering(value: NoteValue) -> Event {
    note(Step::G, value)
}

/// Applies what `entry` answered, which is to leave every tuplet its span.
fn put(session: &mut Session, entry: Option<Entry>) -> Entry {
    let entry = entry.expect("the entry is taken");
    let expected = tuplet_spans(session.score());
    let commands = entry.commands.clone();
    keeping(session, expected, |session| {
        session.apply(commands).expect("the entry applies");
    });
    entry
}

/// A 4/4 bar opening with a triplet of eighths holding `members`.
fn triplet_bar(members: Vec<Event>) -> Score {
    use NoteValue::{Half, Quarter};
    scored(vec![joined(vec![
        tupled(TRIPLET, members),
        vec![rest(Quarter), rest(Half)],
    ])])
}

fn empty_triplet() -> Vec<Event> {
    use NoteValue::Eighth;
    vec![rest(Eighth), rest(Eighth), rest(Eighth)]
}

fn begun_triplet() -> Vec<Event> {
    use NoteValue::Eighth;
    vec![note(Step::C, Eighth), rest(Eighth), rest(Eighth)]
}

#[test]
fn inside_two_keys_complete_a_triplet() {
    let _font = font_or_skip!();
    use NoteValue::Eighth;
    for mode in ENTRY_MODES {
        let empty = || vec![Event::Rest(Rest::new(Duration::Measure))];
        let mut session = opened(scored(vec![empty(), empty()]));
        let mut keys = started(&session);
        let with = with(Eighth, mode);
        let first = down(&mut session, &mut keys, 60, with);
        let change = session.make_tuplet(&first.entered, TRIPLET, Some(mode));
        kept(&mut session, spans(&[beats(1, 4)]), change);
        keys.entered(&session, &first.entered);
        keys.key(&mut session, KeyEvent::Up(60), true, with)
            .expect("a release");

        // Two keys held together make a chord at the second place.
        let second = down(&mut session, &mut keys, 63, with);
        assert_eq!(second.onset, beats(1, 12), "{mode:?}");
        let chord = down(&mut session, &mut keys, 69, with);
        assert_eq!(chord.entered.len(), 2);
        for key in [63, 69] {
            keys.key(&mut session, KeyEvent::Up(key), true, with)
                .expect("a release");
        }
        // The same black key on the last place, tied to the one before it.
        tap(&mut session, &mut keys, 63, with);
        let [from, to] = [1, 2].map(|index| events(&session, 0)[index].ids()[1]);
        session
            .apply(vec![Command::AddSpanner {
                spanner: Spanner::new(SpannerKind::Tie, from, to),
            }])
            .expect("the tie goes on");
        assert_eq!(
            keys.caret(&session, None).map(|caret| caret.onset),
            Some(beats(1, 4))
        );
        tap(&mut session, &mut keys, 64, with);

        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 E8/3:2 E8/3:2] E8 r8 r2",
            "{mode:?}"
        );
        let Event::Chord(altered) = &events(&session, 0)[1] else {
            panic!("a chord");
        };
        assert!(altered.notes[0].accidental.is_some());
        assert_eq!(ties(&session), 1);
    }
}

#[test]
fn inside_a_click_lands_on_the_nearest_place() {
    let _font = font_or_skip!();
    use NoteValue::Eighth;
    let session = opened(triplet_bar(empty_triplet()));
    // A point on a rest rounds to the grid of the value in the tuplet, and
    // stays within the rests.
    for (across, onset) in [(0.1, 0), (0.3, 1), (0.6, 2), (0.95, 2)] {
        let entry = session.entry(
            in_first_quarter(across),
            None,
            entering(Eighth),
            EntryMode::Insert,
        );
        assert_eq!(
            entry.map(|entry| entry.onset),
            Some(beats(onset, 12)),
            "{across}"
        );
    }

    // On a note it rounds to the nearest member.
    let notes = vec![note(Step::C, Eighth), note(Step::D, Eighth), rest(Eighth)];
    let mut session = opened(triplet_bar(notes));
    for (across, onset) in [(0.1, 0), (0.25, 1), (0.45, 1), (0.6, 2)] {
        let entry = session.entry(
            in_first_quarter(across),
            None,
            entering(Eighth),
            EntryMode::Overwrite,
        );
        assert_eq!(
            entry.map(|entry| entry.onset),
            Some(beats(onset, 12)),
            "{across}"
        );
    }
    // Insert puts a click on the first note before the tuplet.
    let on_second = session.entry(
        in_first_quarter(0.4),
        None,
        entering(Eighth),
        EntryMode::Insert,
    );
    assert_eq!(on_second, None);
    let entry = session.entry(
        in_first_quarter(0.1),
        None,
        entering(Eighth),
        EntryMode::Insert,
    );
    put(&mut session, entry);
    assert_eq!(shown(&session, 0), "G8 [C8/3:2 D8/3:2 r8/3:2] r8 r2");
}

#[test]
fn inside_a_click_finds_the_place_a_longer_value_fits() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    // A quarter fits only from the second place, whichever rest is clicked.
    let notes = vec![note(Step::C, Eighth), rest(Eighth), rest(Eighth)];
    for mode in ENTRY_MODES {
        for across in [0.4, 0.6, 0.9] {
            let mut session = opened(triplet_bar(notes.clone()));
            let entry = session.entry(in_first_quarter(across), None, entering(Quarter), mode);
            put(&mut session, entry);
            assert_eq!(
                shown(&session, 0),
                "[C8/3:2 G4/3:2] r4 r2",
                "{mode:?} {across}"
            );
        }
    }
}

#[test]
fn inside_a_click_past_the_last_note_goes_after_the_tuplet() {
    let _font = font_or_skip!();
    use NoteValue::Eighth;
    let notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    for mode in ENTRY_MODES {
        let mut session = opened(triplet_bar(notes.to_vec()));
        let entry = session.entry(in_first_quarter(0.95), None, entering(Eighth), mode);
        put(&mut session, entry);
        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 D8/3:2 E8/3:2] G8 r8 r2",
            "{mode:?}"
        );
    }
}

#[test]
fn inside_a_quarter_fills_two_places() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    for mode in ENTRY_MODES {
        let mut session = opened(triplet_bar(empty_triplet()));
        let entry = session.entry(in_first_quarter(0.1), None, entering(Quarter), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[G4/3:2 r8/3:2] r4 r2", "{mode:?}");
        let caret = standing(beats(1, 6));
        let entry = session.entry_at(caret, None, entering(Eighth), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[G4/3:2 G8/3:2] r4 r2");

        let mut session = opened(triplet_bar(begun_triplet()));
        let caret = standing(beats(1, 12));
        let entry = session.entry_at(caret, None, entering(Quarter), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[C8/3:2 G4/3:2] r4 r2", "{mode:?}");
    }

    // The only places of a quarter are the first and third, so a click on a
    // rest between two notes takes the rest's own start.
    let members = vec![note(Step::C, Eighth), rest(Eighth), note(Step::E, Eighth)];
    let mut session = opened(triplet_bar(members));
    let entry = session.entry(
        in_first_quarter(0.5),
        None,
        entering(Quarter),
        EntryMode::Overwrite,
    );
    assert_eq!(put(&mut session, entry).onset, beats(1, 12));
    assert_eq!(shown(&session, 0), "[C8/3:2 G4/3:2] r4 r2");
}

#[test]
fn inside_a_sixteenth_leaves_a_sixteenth_rest() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Sixteenth};
    for mode in ENTRY_MODES {
        let mut session = opened(triplet_bar(begun_triplet()));
        let last = events(&session, 0)[2].id();
        let caret = standing(beats(1, 12));
        let entry = session.entry_at(caret, None, entering(Sixteenth), mode);
        put(&mut session, entry);
        assert_eq!(
            shown(&session, 0),
            "[C8/3:2 G16/3:2 r16/3:2 r8/3:2] r4 r2",
            "{mode:?}"
        );
        assert_eq!(events(&session, 0)[3].id(), last);

        // Off the grid of its value, the caret's onset is kept.
        let caret = standing(beats(1, 8));
        let entry = session.entry_at(caret, None, entering(Eighth), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[C8/3:2 G16/3:2 G8/3:2 r16/3:2] r4 r2");
    }
}

#[test]
fn inside_too_long_is_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut session = opened(triplet_bar(begun_triplet()));
    let before = json(&session);
    for mode in ENTRY_MODES {
        for (onset, value) in [(beats(1, 6), Quarter), (beats(1, 12), Half)] {
            let caret = standing(onset);
            let entry = session.entry_at(caret, None, entering(value), mode);
            assert_eq!(entry, None, "{mode:?} {value:?}");
        }
        let mut keys = started(&session);
        let first = events(&session, 0)[0].id();
        keys.entered(&session, &[first]);
        let pressed = keys.key(&mut session, KeyEvent::Down(60), true, with(Half, mode));
        assert_eq!(pressed, Ok(Pressed::Refused));
    }
    assert_eq!(json(&session), before);

    // A flag without a ratio leaves no tuplet to fill.
    let mut flagged = note(Step::C, Eighth);
    let Event::Chord(chord) = &mut flagged else {
        panic!("a chord");
    };
    chord.tuplet_start = true;
    let session = opened(scored(vec![vec![flagged, rest(Eighth)]]));
    let caret = standing(beats(0, 1));
    let entry = session.entry_at(caret, None, entering(Eighth), EntryMode::Overwrite);
    assert_eq!(entry, None);
}

#[test]
fn inside_insert_never_replaces_a_note() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let members = vec![note(Step::C, Eighth), rest(Eighth), note(Step::E, Eighth)];
    let mut session = opened(triplet_bar(members));
    for (onset, event) in [
        (beats(1, 6), entering(Eighth)),
        (beats(1, 6), rest(Eighth)),
        (beats(1, 12), entering(Quarter)),
    ] {
        let caret = standing(onset);
        let entry = session.entry_at(caret, None, event, EntryMode::Insert);
        assert_eq!(entry, None, "{onset}");
    }

    let last = events(&session, 0)[2].clone();
    let caret = standing(beats(1, 12));
    let entry = session.entry_at(caret, None, entering(Eighth), EntryMode::Insert);
    put(&mut session, entry);
    assert_eq!(shown(&session, 0), "[C8/3:2 G8/3:2 E8/3:2] r4 r2");
    assert_eq!(events(&session, 0)[2], last);
    assert_eq!(events(&session, 0)[2].id(), last.id());

    let click = in_first_quarter(0.75);
    let entry = session.entry(click, None, entering(Eighth), EntryMode::Insert);
    assert_eq!(entry, None);
}

#[test]
fn inside_overwrite_replaces_a_note() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let mut members = vec![
        note(Step::C, Eighth),
        note(Step::D, Eighth),
        note(Step::D, Eighth),
    ];
    members[1].directions_mut().push(dynamic("p"));
    let plain = triplet_bar(members);

    // A tie on the note replaced goes with it; a slur goes on to the note
    // written there.
    let mut tied = plain.clone();
    tie(&mut tied, (0, 1), (0, 2));
    let mut slurred = plain.clone();
    let [from, to] =
        [0, 1].map(|index| plain.parts[0].staves[0].measures[0].voices[0].events[index].id());
    slurred.parts[0]
        .spanners
        .push(Spanner::new(SpannerKind::Slur, from, to));
    slurred.assign_ids();
    for (score, curves) in [(tied, 0), (slurred, 1)] {
        let mut session = opened(score);
        let at = standing(beats(1, 12));
        let entry = session.entry_at(at, None, entering(Eighth), EntryMode::Overwrite);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[C8/3:2 G8/3:2 D8/3:2] r4 r2");
        assert_eq!(events(&session, 0)[1].directions(), [dynamic("p")]);
        let spanners = &session.score().parts[0].spanners;
        assert_eq!(spanners.len(), curves);
        for slur in spanners {
            assert_eq!((slur.from, slur.to), (from, events(&session, 0)[1].id()));
        }
    }

    let mut session = opened(plain);
    let at = standing(beats(0, 1));
    let entry = session.entry_at(at, None, entering(Quarter), EntryMode::Overwrite);
    put(&mut session, entry);
    assert_eq!(shown(&session, 0), "[G4/3:2 D8/3:2] r4 r2");
    assert_eq!(
        events(&session, 0)[0].directions(),
        [dynamic("p")].map(|mut p| {
            // It stays at its moment, now past the start of the note it is on.
            p.offset = beats(1, 12);
            p
        })
    );
}

#[test]
fn inside_a_rest_moves_the_caret_on() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    for mode in ENTRY_MODES {
        let mut session = opened(triplet_bar(begun_triplet()));
        let mut keys = started(&session);
        let first = events(&session, 0)[0].id();
        keys.entered(&session, &[first]);
        for onset in [beats(1, 6), beats(1, 4)] {
            let expected = tuplet_spans(session.score());
            let pressed = keeping(&mut session, expected, |session| {
                keys.rest(session, with(Eighth, mode))
            });
            let Ok(Pressed::Entered(entry)) = pressed else {
                panic!("the rest goes in: {pressed:?}");
            };
            assert_eq!(entry.entered.len(), 1);
            assert!(entry.heard.is_empty());
            assert_eq!(
                keys.caret(&session, None).map(|caret| caret.onset),
                Some(onset),
                "{mode:?}"
            );
        }
        assert_eq!(shown(&session, 0), "[C8/3:2 r8/3:2 r8/3:2] r4 r2");

        let caret = standing(beats(1, 12));
        let entry = session.entry_at(caret, None, rest(Quarter), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[C8/3:2 r4/3:2] r4 r2");
    }
}

#[test]
fn inside_the_next_entry_goes_after_the_tuplet() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let second = [Step::E, Step::F, Step::A].map(|step| note(step, Eighth));

    // Room for a tuplet asked for right before another one: insert pushes the
    // other, and overwrite does not write over it.
    for opening in [note(Step::E, Eighth), rest(Eighth)] {
        let mut after = second.to_vec();
        after[0] = opening;
        let score = scored(vec![joined(vec![
            vec![note(Step::C, Eighth)],
            tupled(TRIPLET, after),
            vec![rest(Quarter), rest(Quarter), rest(Eighth)],
        ])]);
        let mut session = opened(score);
        let held = ids(&session, 0, &[0]);
        assert_eq!(
            session.make_tuplet(&held, TRIPLET, Some(EntryMode::Overwrite)),
            Err(RhythmRefusal::NoRoom)
        );
        let change = session.make_tuplet(&held, TRIPLET, Some(EntryMode::Insert));
        kept(&mut session, spans(&[beats(1, 4), beats(1, 4)]), change);
        assert!(shown(&session, 0).starts_with("[C8/3:2 r8/3:2 r8/3:2] ["));
    }

    for (mode, expected) in [
        (
            EntryMode::Insert,
            "[C8/3:2 D8/3:2 E8/3:2] G8 [E8/3:2 F8/3:2 A8/3:2] r8 r4",
        ),
        (
            EntryMode::Overwrite,
            "[C8/3:2 D8/3:2 E8/3:2] [G8/3:2 F8/3:2 A8/3:2] r4 r4",
        ),
    ] {
        let mut session = opened(scored(vec![joined(vec![
            tupled(TRIPLET, begun_triplet()),
            tupled(TRIPLET, second.to_vec()),
            vec![rest(Quarter), rest(Quarter)],
        ])]));
        let mut keys = started(&session);
        let first = events(&session, 0)[0].id();
        keys.entered(&session, &[first]);
        let with = with(Eighth, mode);
        tap(&mut session, &mut keys, 62, with);
        tap(&mut session, &mut keys, 64, with);
        let expected_spans = if mode == EntryMode::Insert {
            // The second tuplet moves whole.
            tuplet_spans(session.score())
        } else {
            spans(&[beats(1, 4), beats(1, 4)])
        };
        let pressed = keeping(&mut session, expected_spans, |session| {
            keys.key(session, KeyEvent::Down(67), true, with)
        });
        assert!(matches!(pressed, Ok(Pressed::Entered(_))), "{pressed:?}");
        assert_eq!(shown(&session, 0), expected, "{mode:?}");
    }
}

/// A style that hides the number, which a tuplet must not lose.
fn hidden() -> TupletStyle {
    TupletStyle {
        number: TupletNumber::Hidden,
        ..TupletStyle::default()
    }
}

fn hiding(mut members: Vec<Event>) -> Vec<Event> {
    match members.first_mut() {
        Some(Event::Chord(chord)) => chord.tuplet_style = hidden(),
        Some(Event::Rest(rest)) => rest.tuplet_style = hidden(),
        None => {}
    }
    members
}

fn style(event: &Event) -> TupletStyle {
    match event {
        Event::Chord(chord) => chord.tuplet_style,
        Event::Rest(rest) => rest.tuplet_style,
    }
}

#[test]
fn inside_the_first_place_keeps_start_and_style() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let score = scored(vec![joined(vec![
        hiding(tupled(TRIPLET, empty_triplet())),
        vec![rest(Quarter), rest(Half)],
    ])]);

    for mode in ENTRY_MODES {
        let mut session = opened(score.clone());
        let others = ids(&session, 0, &[1, 2]);
        let entry = session.entry(in_first_quarter(0.1), None, entering(Eighth), mode);
        put(&mut session, entry);
        assert_eq!(
            shown(&session, 0),
            "[G8/3:2 r8/3:2 r8/3:2] r4 r2",
            "{mode:?}"
        );
        assert_eq!(style(&events(&session, 0)[0]), hidden());
        assert_eq!(ids(&session, 0, &[1, 2]), others);

        // The other end carries its flag over in the same way.
        let entry = session.entry_at(standing(beats(1, 12)), None, entering(Quarter), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[G8/3:2 G4/3:2] r4 r2");
    }

    // The caret at the start fills a first rest too, in either mode.
    let at_start = standing(beats(0, 1));
    for mode in ENTRY_MODES {
        let mut session = opened(score.clone());
        let entry = session.entry_at(at_start, None, entering(Eighth), mode);
        put(&mut session, entry);
        assert_eq!(shown(&session, 0), "[G8/3:2 r8/3:2 r8/3:2] r4 r2");
        assert_eq!(style(&events(&session, 0)[0]), hidden());
    }

    // A tuplet written without flags stays without.
    let mut bare = empty_triplet();
    for event in &mut bare {
        if let Event::Rest(rest) = event {
            rest.duration = rest.duration.with_tuplet(TRIPLET);
        }
    }
    bare.extend([rest(Quarter), rest(Half)]);
    let mut session = opened(scored(vec![bare]));
    let entry = session.entry_at(at_start, None, entering(Eighth), EntryMode::Overwrite);
    put(&mut session, entry);
    assert_eq!(shown(&session, 0), "G8/3:2 r8/3:2 r8/3:2 r4 r2");
}

#[test]
fn inside_a_tremolo_is_still_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Half, Quarter};
    let paired = Duration::new(Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(3));
    let session = opened(scored(vec![vec![
        Event::Chord(first),
        written(Step::E, paired),
        rest(Half),
    ]]));
    for mode in ENTRY_MODES {
        for onset in [beats(1, 4), beats(3, 8)] {
            let entry = session.entry_at(standing(onset), None, entering(Quarter), mode);
            assert_eq!(entry, None, "{mode:?} {onset}");
        }
    }
    let entry = session.entry_at(
        standing(beats(0, 1)),
        None,
        entering(Quarter),
        EntryMode::Overwrite,
    );
    assert_eq!(entry, None);
}

#[test]
fn inside_delete_keeps_a_hidden_number_hidden() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let notes = [Step::C, Step::D, Step::E].map(|step| note(step, Eighth));
    let score = scored(vec![joined(vec![
        hiding(tupled(TRIPLET, notes.to_vec())),
        vec![rest(Quarter), rest(Half)],
    ])]);
    let first = score.parts[0].staves[0].measures[0].voices[0].events[0].ids()[1];
    for delete in [true, false] {
        let mut session = opened(score.clone());
        let change = if delete {
            session.deletion(&[first])
        } else {
            session.rest_toggle(&[first])
        };
        let change = change.expect("there is something to do");
        kept(&mut session, spans(&[beats(1, 4)]), Ok(change));
        assert_eq!(shown(&session, 0), "[r8/3:2 D8/3:2 E8/3:2] r4 r2");
        assert_eq!(style(&events(&session, 0)[0]), hidden(), "{delete}");
    }
}

#[test]
fn take_leaves_the_caret_where_a_rest_can_go() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let mut session = opened(scored(vec![vec![
        note(Step::C, Eighth),
        rest(Eighth),
        rest(Quarter),
        rest(Half),
    ]]));
    make(&mut session, 0, &[0], None, beats(1, 4));
    let mut keys = KeyEntry::default();
    let last = ids(&session, 0, &[2]);
    keys.start(&session, &last, None, 0);
    let caret = keys.caret(&session, None).expect("entry has started");
    assert_eq!(caret.onset, beats(1, 6), "premise: at the third place");

    let change = session.take_tuplet(&last);
    kept(&mut session, BTreeMap::new(), change);

    // The place is gone with the tuplet, and no written rest ends there.
    let caret = keys.caret(&session, None).expect("still entering");
    assert_eq!(caret.onset, beats(1, 8));
    let with = With {
        value: Eighth,
        voice: None,
        mode: EntryMode::Insert,
    };
    let pressed = keys.rest(&mut session, with).expect("a good batch");
    assert!(matches!(pressed, Pressed::Entered(_)));
}

/// A pickup, or a bar a time change left short, is as long as its music: one
/// voice of it must not grow alone.
#[test]
fn a_short_bar_does_not_grow() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    for entering in MODES {
        let session = opened(scored(vec![vec![note(Step::C, Quarter)]]));
        let held = ids(&session, 0, &[0]);
        let refused = Err(RhythmRefusal::NoRoom);
        assert_eq!(session.make_tuplet(&held, TRIPLET, entering), refused);
        assert_eq!(session.dot_toggle(&held, 1), refused);
        assert_eq!(session.revaluing(&held, Half), refused);
    }

    // The rests in it still give room.
    for entering in MODES {
        let mut session = opened(scored(vec![vec![note(Step::C, Eighth), rest(Eighth)]]));
        make(&mut session, 0, &[0], entering, beats(1, 4));
        assert_eq!(shown(&session, 0), "[C8/3:2 r8/3:2 r8/3:2]");
    }

    // A voice that stops early in a full bar may use what it left unwritten.
    let mut score = scored(vec![vec![note(Step::C, Half), note(Step::D, Half)]]);
    let mut second = Voice::new(2);
    second.events.push(note(Step::E, Quarter));
    score.parts[0].staves[0].measures[0].voices.push(second);
    score.assign_ids();
    let session = opened(score);
    let short = session.score().parts[0].staves[0].measures[0].voices[1].events[0].id();
    assert!(session.dot_toggle(&[short], 1).is_ok());
}

const QUINTUPLET: TupletRatio = TupletRatio::new(5, 4);

#[test]
fn change_to_more_places_fills_them_with_rests() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let cases = [
        (
            [Step::C, Step::D, Step::E]
                .map(|step| note(step, Eighth))
                .to_vec(),
            "[C8/5:4 D8/5:4 E8/5:4 r8/5:4 r8/5:4] r2",
        ),
        (
            vec![note(Step::C, Quarter), note(Step::D, Eighth)],
            "[C4/5:4 D8/5:4 r8/5:4 r8/5:4] r2",
        ),
    ];
    for (members, want) in cases {
        let mut session = opened(scored(vec![joined(vec![
            tupled(TRIPLET, members),
            vec![rest(Quarter), rest(Half)],
        ])]));
        let held = ids(&session, 0, &[0]);

        let change = session.change_tuplet(&held, QUINTUPLET);
        kept(&mut session, spans(&[beats(1, 2)]), change);

        assert_eq!(shown(&session, 0), want);
    }
}

#[test]
fn change_to_fewer_places_moves_what_follows_earlier() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Quarter};
    let mut session = opened(scored(vec![joined(vec![
        tupled(
            QUINTUPLET,
            vec![
                note(Step::C, Eighth),
                note(Step::D, Eighth),
                rest(Eighth),
                rest(Eighth),
                rest(Eighth),
            ],
        ),
        vec![note(Step::E, Quarter), rest(Quarter)],
    ])]));
    let held = ids(&session, 0, &[1]);

    let change = session.change_tuplet(&held, TRIPLET);
    kept(&mut session, spans(&[beats(1, 4)]), change);

    assert_eq!(shown(&session, 0), "[C8/3:2 D8/3:2 r8/3:2] E4 r2");
}

#[test]
fn change_without_room_is_refused() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let notes = |steps: &[Step]| steps.iter().map(|&step| note(step, Eighth)).collect();
    let mut held_rest = rest(Eighth);
    *held_rest.fermata_mut() = Some(Fermata {
        shape: FermataShape::Normal,
        placement: None,
    });
    let session = opened(scored(vec![
        joined(vec![
            tupled(
                QUINTUPLET,
                joined(vec![
                    notes(&[Step::C, Step::D, Step::E, Step::F]),
                    vec![rest(Eighth)],
                ]),
            ),
            vec![rest(Half)],
        ]),
        joined(vec![
            tupled(
                QUINTUPLET,
                joined(vec![
                    notes(&[Step::C, Step::D, Step::E]),
                    vec![rest(Eighth), held_rest],
                ]),
            ),
            vec![rest(Half)],
        ]),
        joined(vec![
            tupled(TRIPLET, notes(&[Step::C, Step::D, Step::E])),
            [Step::F, Step::G, Step::A]
                .map(|step| note(step, Quarter))
                .to_vec(),
        ]),
    ]));

    let refused = [
        ("notes", 0, TRIPLET, RhythmRefusal::NoRoomInTuplet),
        ("a fermata", 1, TRIPLET, RhythmRefusal::NoRoomInTuplet),
        ("a full bar", 2, QUINTUPLET, RhythmRefusal::NoRoom),
        ("17", 2, TupletRatio::new(17, 2), RhythmRefusal::NotATuplet),
    ];
    for (case, measure, ratio, why) in refused {
        let held = ids(&session, measure, &[0]);
        assert_eq!(session.change_tuplet(&held, ratio), Err(why), "{case}");
    }
    let held = ids(&session, 2, &[0]);
    assert_eq!(session.change_tuplet(&held, TRIPLET), Ok(Vec::new()));
}

#[test]
fn ratio_is_that_of_the_one_tuplet_held() {
    let _font = font_or_skip!();
    use NoteValue::{Eighth, Half, Quarter};
    let paired = Duration::new(Half).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
    first.tremolo = Some(Tremolo::alternating(3));
    let triplet = || {
        tupled(
            TRIPLET,
            [Step::C, Step::D, Step::E]
                .map(|s| note(s, Eighth))
                .to_vec(),
        )
    };
    let session = opened(scored(vec![
        joined(vec![
            triplet(),
            triplet(),
            vec![note(Step::F, Quarter), rest(Quarter)],
        ]),
        vec![Event::Chord(first), written(Step::E, paired), rest(Half)],
    ]));

    let cases: [(&str, usize, &[usize], _); 5] = [
        ("one member", 0, &[1], Some(TRIPLET)),
        ("all members", 0, &[2, 0, 1], Some(TRIPLET)),
        ("two tuplets", 0, &[0, 3], None),
        ("a note outside", 0, &[0, 6], None),
        ("a tremolo", 1, &[0], None),
    ];
    for (case, measure, held, ratio) in cases {
        let held = ids(&session, measure, held);
        assert_eq!(session.tuplet_ratio(&held), ratio, "{case}");
    }
}
