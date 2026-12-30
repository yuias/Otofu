//! Turning notes into grace notes and back, and the stroke through a grace's
//! stem.

use otofu_document::Document;
use otofu_drawlist::Rect;
use otofu_engrave::EngraveOptions;
use otofu_engrave::Layout;
use otofu_engrave::layout::MarkRole;
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Beats, Blank, Chord, Clef, Command, Direction, DirectionKind, Duration, Event,
    Grace, Id, Lyric, LyricAlign, Note, NotePlacement, NoteValue, Pitch, Rest, Score, Spanner,
    SpannerKind, Step, Syllabic, TimeSignature, TupletRatio, Voice,
};
use otofu_session::{Entry, GraceRefusal, Session};
use std::collections::{BTreeMap, BTreeSet};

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

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

/// One treble staff of four-four, one bar for each entry.
fn scored(bars: Vec<Vec<Event>>) -> Score {
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE],
        measures: bars.len() as u32,
        ..Blank::default()
    });
    for (measure, events) in score.parts[0].staves[0].measures.iter_mut().zip(bars) {
        measure.voices[0].events = events;
    }
    score.assign_ids();
    score
}

fn chord_of(step: Step, value: NoteValue) -> Chord {
    Chord::single(Pitch::new(step, 0, 4), Duration::new(value))
}

fn note(step: Step, value: NoteValue) -> Event {
    Event::Chord(chord_of(step, value))
}

fn quarter(step: Step) -> Event {
    note(step, NoteValue::Quarter)
}

/// Four quarters C D E F, a full bar.
fn four() -> Vec<Event> {
    [Step::C, Step::D, Step::E, Step::F].map(quarter).to_vec()
}

fn rest_of(value: NoteValue) -> Event {
    Event::Rest(Rest::new(Duration::new(value)))
}

fn whole_rest() -> Event {
    Event::Rest(Rest::new(Duration::Measure))
}

fn grace(step: Step, value: NoteValue, slash: bool) -> Grace {
    let mut grace = Grace::single(Pitch::new(step, 0, 4), value);
    grace.slash = slash;
    grace
}

/// `event`, a chord, led to by `graces`.
fn graced(mut event: Event, graces: Vec<Grace>) -> Event {
    if let Event::Chord(chord) = &mut event {
        chord.graces = graces;
    }
    event
}

/// Three quarter triplets' worth of eighths.
fn triplet(steps: [Step; 3]) -> Vec<Event> {
    let duration = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
    steps
        .into_iter()
        .enumerate()
        .map(|(index, step)| {
            let mut chord = Chord::single(Pitch::new(step, 0, 4), duration);
            chord.tuplet_start = index == 0;
            chord.tuplet_stop = index == 2;
            Event::Chord(chord)
        })
        .collect()
}

fn events(session: &Session, bar: usize) -> &[Event] {
    &session.score().parts[0].staves[0].measures[bar].voices[0].events
}

fn chord(session: &Session, bar: usize, index: usize) -> &Chord {
    match &events(session, bar)[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("event {index} of bar {bar} is a rest"),
    }
}

/// The id of the first note of a chord.
fn head(session: &Session, bar: usize, index: usize) -> Id {
    chord(session, bar, index).notes[0].id
}

/// The id of the note of a grace.
fn grace_head(session: &Session, bar: usize, index: usize, grace: usize) -> Id {
    chord(session, bar, index).graces[grace].notes[0].id
}

fn step_of(note: &Note) -> Step {
    match note.placement {
        NotePlacement::Pitched(pitch) => pitch.step,
        NotePlacement::Unpitched { .. } => panic!("a pitched note"),
    }
}

/// Each event as written: a note by its step, a rest as `None`, with its value.
fn shape(events: &[Event]) -> Vec<(Option<Step>, NoteValue)> {
    events
        .iter()
        .map(|event| {
            let step = match event {
                Event::Chord(chord) => Some(step_of(&chord.notes[0])),
                Event::Rest(_) => None,
            };
            let value = event.duration().value().unwrap_or(NoteValue::Whole);
            (step, value)
        })
        .collect()
}

/// The graces of a chord: the step, value and stroke of each.
fn graces(chord: &Chord) -> Vec<(Step, NoteValue, bool)> {
    chord
        .graces
        .iter()
        .map(|grace| (step_of(&grace.notes[0]), grace.value, grace.slash))
        .collect()
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is plain data")
}

/// [`json`] with the curves in one order. An undo adds the curves it puts back
/// at the end of the list, last removed first, so where a batch removes two,
/// Delete's included, their order is not restored.
fn json_curves_sorted(session: &Session) -> String {
    let mut score = session.score().clone();
    for part in &mut score.parts {
        part.spanners.sort_by_key(|spanner| spanner.id);
    }
    serde_json::to_string(&score).expect("a score is plain data")
}

type Written = fn(&Session) -> String;

/// How long each voice of each bar runs, and what its metre holds.
fn bar_lengths(score: &Score) -> BTreeMap<(usize, usize, u8), (Beats, Beats)> {
    let mut lengths = BTreeMap::new();
    for (staff, held) in score.parts[0].staves.iter().enumerate() {
        let mut time = TimeSignature::new(4, 4);
        for (bar, measure) in held.measures.iter().enumerate() {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            for voice in &measure.voices {
                lengths.insert(
                    (staff, bar, voice.number),
                    (voice.length(&time), time.measure_length()),
                );
            }
        }
    }
    lengths
}

fn assert_ids_unique(score: &Score) {
    let ids: Vec<Id> = score.ids().collect();
    let unique: BTreeSet<Id> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "an id names two things");
}

/// Applies a planned batch and holds it to what every edit must keep: each bar
/// full or as long as it was, no id twice, and one undo and redo.
fn applied(session: &mut Session, commands: Vec<Command>) {
    applied_as(session, commands, json);
}

/// [`applied`], comparing the scores as `written` writes them.
fn applied_as(session: &mut Session, commands: Vec<Command>, written: Written) {
    let before = written(session);
    let lengths = bar_lengths(session.score());

    session.apply(commands).expect("the batch applies");

    for (place, (length, metre)) in bar_lengths(session.score()) {
        let held = lengths.get(&place).map(|&(length, _)| length);
        assert!(
            length == metre || held == Some(length),
            "{place:?} runs {length}"
        );
    }
    assert_ids_unique(session.score());
    let after = written(session);
    session.undo().expect("one step to undo");
    assert_eq!(written(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(written(session), after);
    assert_ids_unique(session.score());
}

/// [`Session::grace_toggle`] on `ids`, applied.
fn toggle(session: &mut Session, ids: &[Id]) -> Entry {
    toggle_as(session, ids, json)
}

fn toggle_as(session: &mut Session, ids: &[Id], written: Written) -> Entry {
    let (before, revision) = (json(session), session.revision());
    let entry = session.grace_toggle(ids).expect("the gesture is taken");
    assert_eq!(json(session), before, "planning leaves the score");
    assert_eq!(session.revision(), revision);
    applied_as(session, entry.commands.clone(), written);
    entry
}

fn refused(session: &mut Session, ids: &[Id], why: GraceRefusal) {
    let before = json(session);
    assert_eq!(session.grace_toggle(ids), Err(why));
    assert_eq!(json(session), before);
    assert_eq!(session.revision(), 0);
    assert!(!session.can_undo());
}

#[test]
fn toggle_makes_a_lone_slashed_eighth() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![four(), vec![whole_rest()]]), font);
    let c = head(&session, 0, 0);

    let entry = toggle(&mut session, &[c]);

    assert_eq!(entry.entered, [c]);
    assert_eq!(entry.onset, Beats::default());
    assert_eq!(
        shape(events(&session, 0)),
        [
            (Some(Step::D), NoteValue::Quarter),
            (Some(Step::E), NoteValue::Quarter),
            (Some(Step::F), NoteValue::Quarter),
            (None, NoteValue::Quarter),
        ]
    );
    assert_eq!(
        graces(chord(&session, 0, 0)),
        [(Step::C, NoteValue::Eighth, true)]
    );
    assert_eq!(grace_head(&session, 0, 0, 0), c, "the note keeps its id");
}

#[test]
fn toggle_keeps_a_shorter_value() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![vec![
            note(Step::C, NoteValue::Sixteenth),
            note(Step::D, NoteValue::Sixteenth),
            note(Step::E, NoteValue::Eighth),
            note(Step::F, NoteValue::Half),
            quarter(Step::G),
        ]]),
        font,
    );
    let c = head(&session, 0, 0);
    let half = head(&session, 0, 3);

    toggle(&mut session, &[c]);
    assert_eq!(
        graces(chord(&session, 0, 0)),
        [(Step::C, NoteValue::Sixteenth, true)]
    );

    toggle(&mut session, &[half]);
    assert_eq!(
        graces(chord(&session, 0, 2)),
        [(Step::F, NoteValue::Eighth, true)],
        "a half becomes an eighth"
    );
}

#[test]
fn toggle_puts_a_run_in_order_before_the_graces_there() {
    let font = font_or_skip!();
    // Three quarters before a note: a run of three, and the bar filled again.
    let mut session = opened(scored(vec![four()]), font);
    let held = [0, 1, 2].map(|index| head(&session, 0, index));

    let entry = toggle(&mut session, &held);

    assert_eq!(entry.entered, held);
    assert_eq!(
        graces(chord(&session, 0, 0)),
        [
            (Step::C, NoteValue::Eighth, false),
            (Step::D, NoteValue::Eighth, false),
            (Step::E, NoteValue::Eighth, false),
        ]
    );
    assert_eq!(step_of(&chord(&session, 0, 0).notes[0]), Step::F);
    assert_eq!(events(&session, 0).len(), 3, "a quarter and two rests");
    let target = chord(&session, 0, 0).graces[0].id;
    assert!(
        session
            .layout()
            .pages
            .iter()
            .flat_map(Layout::page_marks)
            .any(|mark| mark.role() == MarkRole::Beam
                && mark.source.is_some_and(|source| source.id == target)),
        "the run is beamed"
    );

    // Notes that had graces of their own, before a note that has one.
    let mut session = opened(
        scored(vec![vec![
            graced(
                quarter(Step::C),
                vec![grace(Step::A, NoteValue::Eighth, true)],
            ),
            quarter(Step::D),
            graced(
                quarter(Step::F),
                vec![grace(Step::G, NoteValue::Eighth, true)],
            ),
            quarter(Step::B),
        ]]),
        font_or_skip!(),
    );
    let held = [head(&session, 0, 1), head(&session, 0, 0)];

    toggle(&mut session, &held);

    assert_eq!(
        graces(chord(&session, 0, 0)),
        [Step::A, Step::C, Step::D, Step::G].map(|step| (step, NoteValue::Eighth, false))
    );
}

#[test]
fn toggle_keeps_a_chord_whole() {
    let font = font_or_skip!();
    let mut thirds = chord_of(Step::C, NoteValue::Quarter);
    thirds.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
    thirds.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
    let mut session = opened(
        scored(vec![vec![
            Event::Chord(thirds),
            quarter(Step::D),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let ids: Vec<Id> = chord(&session, 0, 0).notes.iter().map(|n| n.id).collect();

    let entry = toggle(&mut session, &ids[1..2]);

    assert_eq!(entry.entered, ids);
    let made = &chord(&session, 0, 0).graces;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].notes.iter().map(|n| n.id).collect::<Vec<_>>(), ids);
}

#[test]
fn toggle_over_a_barline() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![
            four(),
            vec![
                quarter(Step::G),
                rest_of(NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        ]),
        font,
    );
    let f = head(&session, 0, 3);

    let entry = toggle(&mut session, &[f]);

    assert_eq!(entry.onset, Beats::default());
    assert_eq!(
        shape(events(&session, 0))[3],
        (None, NoteValue::Quarter),
        "a rest is left behind"
    );
    assert_eq!(
        graces(chord(&session, 1, 0)),
        [(Step::F, NoteValue::Eighth, true)]
    );
}

#[test]
fn toggle_keeps_the_staff_a_note_is_drawn_on() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        clefs: vec![Clef::TREBLE, Clef::BASS],
        measures: 1,
        ..Blank::default()
    });
    let mut across = chord_of(Step::C, NoteValue::Quarter);
    across.staff_shift = 1;
    score.parts[0].staves[0].measures[0].voices[0].events = vec![
        Event::Chord(across),
        quarter(Step::D),
        rest_of(NoteValue::Half),
    ];
    score.assign_ids();
    let mut session = opened(score, font);
    let c = head(&session, 0, 0);

    toggle(&mut session, &[c]);
    assert_eq!(chord(&session, 0, 0).graces[0].staff_shift, 1);

    toggle(&mut session, &[c]);
    assert_eq!(chord(&session, 0, 0).staff_shift, 1);
    assert_eq!(chord(&session, 0, 1).staff_shift, 0);
}

#[test]
fn toggle_without_a_note_after_it_is_refused() {
    let font = font_or_skip!();
    let mut session = opened(
        scored(vec![
            vec![
                quarter(Step::C),
                quarter(Step::D),
                rest_of(NoteValue::Quarter),
                quarter(Step::E),
            ],
            vec![rest_of(NoteValue::Half), note(Step::F, NoteValue::Half)],
            vec![
                quarter(Step::G),
                rest_of(NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        ]),
        font,
    );
    let [c, d] = [0, 1].map(|index| head(&session, 0, index));
    let e = head(&session, 0, 3);
    let last = head(&session, 2, 0);
    let rest = events(&session, 0)[2].id();

    for ids in [vec![d], vec![e], vec![last], vec![c, d]] {
        refused(&mut session, &ids, GraceRefusal::NoNote);
    }
    // One that could go does not go alone.
    refused(&mut session, &[c, last], GraceRefusal::NoNote);
    refused(&mut session, &[rest], GraceRefusal::NoPlace);
    refused(&mut session, &[], GraceRefusal::NoPlace);
}

#[test]
fn toggle_leaves_a_rest_in_a_tuplet() {
    let font = font_or_skip!();
    let mut bar = triplet([Step::C, Step::D, Step::E]);
    bar.extend([quarter(Step::F), rest_of(NoteValue::Half)]);
    let mut session = opened(scored(vec![bar]), font);
    let d = head(&session, 0, 1);

    toggle(&mut session, &[d]);

    assert_eq!(
        shape(&events(&session, 0)[..3]),
        [
            (Some(Step::C), NoteValue::Eighth),
            (None, NoteValue::Eighth),
            (Some(Step::E), NoteValue::Eighth),
        ]
    );
    assert!(events(&session, 0)[1].duration().tuplet().is_some());
    assert_eq!(
        graces(chord(&session, 0, 2)),
        [(Step::D, NoteValue::Eighth, true)]
    );
}

#[test]
fn toggle_prints_the_signs_it_makes_needed() {
    let font = font_or_skip!();
    let mut sharp = chord_of(Step::F, NoteValue::Quarter);
    sharp.notes[0] = Note::new(Pitch::new(Step::F, 1, 4));
    let mut again = sharp.clone();
    sharp.notes[0].accidental = Some(Accidental::Sharp);
    again.notes[0].accidental = None;
    let mut session = opened(
        scored(vec![
            vec![
                Event::Chord(sharp),
                quarter(Step::D),
                quarter(Step::E),
                Event::Chord(again),
            ],
            vec![
                quarter(Step::G),
                rest_of(NoteValue::Quarter),
                rest_of(NoteValue::Half),
            ],
        ]),
        font,
    );
    let f = head(&session, 0, 3);

    toggle(&mut session, &[f]);

    assert_eq!(
        chord(&session, 1, 0).graces[0].notes[0].accidental,
        Some(Accidental::Sharp),
        "the sign of the bar it left no longer reaches it"
    );
}

/// The height the head of `id` is drawn at.
fn height(session: &Session, id: Id) -> f32 {
    let everywhere = Rect::new(0.0, 0.0, 1000.0, 1000.0);
    session
        .within(0, everywhere)
        .into_iter()
        .find(|target| target.source.id == id && target.role == MarkRole::Notehead)
        .map(|target| (target.rect.top + target.rect.bottom) / 2.0)
        .expect("the head is drawn")
}

#[test]
fn toggle_leaves_the_note_where_it_stood_under_an_octave_line() {
    // The line over the first two notes, then over the last two: a grace moves
    // out from under it, or in under it.
    for (from, to, octave) in [(0, 1, 3), (2, 3, 5)] {
        let mut score = scored(vec![four()]);
        let held = &score.parts[0].staves[0].measures[0].voices[0].events;
        let line = Spanner::new(
            SpannerKind::OctaveLine { octaves: 1 },
            held[from].id(),
            held[to].id(),
        );
        score.parts[0].spanners.push(line);
        score.assign_ids();
        let mut session = opened(score, font_or_skip!());
        let d = head(&session, 0, 1);
        let stood = height(&session, d);

        toggle(&mut session, &[d]);

        let made = &chord(&session, 0, 1).graces[0].notes[0];
        assert_eq!(made.id, d);
        assert!(
            matches!(made.placement, NotePlacement::Pitched(pitch) if pitch.octave == octave),
            "{:?}",
            made.placement
        );
        let drawn = height(&session, d);
        assert!((drawn - stood).abs() < 0.2, "{stood} then {drawn}");

        toggle(&mut session, &[d]);
        let drawn = height(&session, d);
        assert!((drawn - stood).abs() < 0.2, "{stood} then {drawn} back");
    }
}

#[test]
fn toggle_takes_ties_slurs_and_syllables_as_delete_does() {
    let font = font_or_skip!();
    let sung = |step, text: &str, syllabic| {
        let mut chord = chord_of(step, NoteValue::Quarter);
        chord.lyrics = vec![Lyric {
            number: 1,
            text: text.to_owned(),
            syllabic,
            extend: false,
            align: LyricAlign::Center,
        }];
        chord
    };
    let mut middle = sung(Step::C, "mid", Syllabic::Middle);
    middle.directions = vec![Direction {
        kind: DirectionKind::Dynamic("mf".to_owned()),
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }];
    let mut score = scored(vec![vec![
        Event::Chord(sung(Step::C, "be", Syllabic::Begin)),
        Event::Chord(middle),
        Event::Chord(sung(Step::E, "end", Syllabic::End)),
        quarter(Step::F),
    ]]);
    let held = &score.parts[0].staves[0].measures[0].voices[0].events;
    let tie = Spanner::new(SpannerKind::Tie, held[0].ids()[1], held[1].ids()[1]);
    let slur = Spanner::new(SpannerKind::Slur, held[1].id(), held[3].id());
    let kept = Spanner::new(SpannerKind::Slur, held[0].id(), held[3].id());
    score.parts[0].spanners.extend([tie, slur, kept]);
    score.assign_ids();
    let mut session = opened(score.clone(), font);
    let mut deleted = opened(score, font_or_skip!());
    let c = head(&session, 0, 1);

    // Two curves come off here; see `json_curves_sorted`.
    toggle_as(&mut session, &[c], json_curves_sorted);
    let gone = deleted.deletion(&[c]).expect("Delete takes it");
    deleted.apply(gone).expect("the deletion applies");

    let spanners = |session: &Session| session.score().parts[0].spanners.clone();
    assert_eq!(spanners(&session), spanners(&deleted));
    // The tie goes; the slur from the note taken runs from the next one.
    assert_eq!(spanners(&session).len(), 2, "both slurs are left");
    let lyrics = |session: &Session, index| chord(session, 0, index).lyrics.clone();
    for index in [0, 1] {
        assert_eq!(lyrics(&session, index), lyrics(&deleted, index));
    }
    assert_eq!(
        chord(&session, 0, 1).directions.len(),
        1,
        "the dynamic moved"
    );
    assert_eq!(
        graces(chord(&session, 0, 1)),
        [(Step::C, NoteValue::Eighth, true)]
    );
}

#[test]
fn toggle_back_pushes_as_insert_does() {
    let font = font_or_skip!();
    let mut bar = four();
    bar[0] = graced(
        quarter(Step::C),
        vec![grace(Step::B, NoteValue::Eighth, true)],
    );
    let mut session = opened(scored(vec![bar]), font);
    let b = grace_head(&session, 0, 0, 0);

    let entry = toggle(&mut session, &[b]);

    assert_eq!(entry.entered, [b]);
    assert_eq!(entry.onset, Beats::default());
    assert_eq!(
        shape(events(&session, 0)),
        [
            (Some(Step::B), NoteValue::Eighth),
            (Some(Step::C), NoteValue::Quarter),
            (Some(Step::D), NoteValue::Quarter),
            (Some(Step::E), NoteValue::Quarter),
            (Some(Step::F), NoteValue::Eighth),
        ]
    );
    assert_eq!(head(&session, 0, 0), b);
    assert!(chord(&session, 0, 1).graces.is_empty());
    assert_eq!(
        shape(events(&session, 1))[0],
        (Some(Step::F), NoteValue::Eighth),
        "into a bar appended for it"
    );
}

#[test]
fn toggle_back_splits_a_run() {
    let font = font_or_skip!();
    let run = [Step::D, Step::E, Step::F]
        .map(|step| grace(step, NoteValue::Eighth, false))
        .to_vec();
    let score = scored(vec![vec![
        graced(quarter(Step::C), run),
        rest_of(NoteValue::Quarter),
        rest_of(NoteValue::Half),
    ]]);
    let mut session = opened(score, font);
    let ids = [0, 1, 2].map(|index| grace_head(&session, 0, 0, index));

    toggle(&mut session, &ids[1..2]);

    assert_eq!(head(&session, 0, 0), ids[1]);
    assert_eq!(
        graces(chord(&session, 0, 0)),
        [(Step::D, NoteValue::Eighth, true)]
    );
    assert_eq!(
        graces(chord(&session, 0, 1)),
        [(Step::F, NoteValue::Eighth, true)]
    );
    assert_eq!(step_of(&chord(&session, 0, 1).notes[0]), Step::C);
}

#[test]
fn toggle_back_a_whole_run_keeps_its_order() {
    let font = font_or_skip!();
    let run = [Step::D, Step::E, Step::F]
        .map(|step| grace(step, NoteValue::Eighth, false))
        .to_vec();
    let bars = vec![
        vec![
            rest_of(NoteValue::Half),
            rest_of(NoteValue::Quarter),
            graced(quarter(Step::C), run),
        ],
        vec![whole_rest()],
    ];
    let mut session = opened(scored(bars.clone()), font);
    let ids = [0, 1, 2].map(|index| grace_head(&session, 0, 2, index));

    // In any order held, they come out in the order of the run. Each pushes
    // the main note further, which Insert splits at the barline on the way.
    let entry = toggle(&mut session, &[ids[2], ids[0], ids[1]]);

    assert_eq!(entry.entered, ids);
    assert_eq!(
        shape(events(&session, 0))[2..],
        [
            (Some(Step::D), NoteValue::Eighth),
            (Some(Step::E), NoteValue::Eighth),
        ]
    );
    assert_eq!(
        shape(events(&session, 1))[..3],
        [
            (Some(Step::F), NoteValue::Eighth),
            (Some(Step::C), NoteValue::Eighth),
            (Some(Step::C), NoteValue::Eighth),
        ]
    );
    for index in 0..3 {
        assert!(chord(&session, 1, index).graces.is_empty());
    }

    // The first and last alone: the middle one goes with the last.
    let mut session = opened(scored(bars), font_or_skip!());
    let ids = [0, 1, 2].map(|index| grace_head(&session, 0, 2, index));
    toggle(&mut session, &[ids[0], ids[2]]);
    assert_eq!(head(&session, 0, 2), ids[0]);
    assert_eq!(head(&session, 0, 3), ids[2]);
    assert_eq!(
        graces(chord(&session, 0, 3)),
        [(Step::E, NoteValue::Eighth, true)]
    );
    assert!(chord(&session, 1, 0).graces.is_empty());
}

#[test]
fn toggle_back_inside_a_tuplet_is_refused() {
    let font = font_or_skip!();
    let mut bar = triplet([Step::C, Step::D, Step::E]);
    for event in &mut bar[..2] {
        *event = graced(event.clone(), vec![grace(Step::B, NoteValue::Eighth, true)]);
    }
    bar.extend([quarter(Step::F), rest_of(NoteValue::Half)]);
    let mut session = opened(scored(vec![bar]), font);
    let first = grace_head(&session, 0, 0, 0);
    let second = grace_head(&session, 0, 1, 0);

    refused(&mut session, &[second], GraceRefusal::NoPlace);
    refused(&mut session, &[first, second], GraceRefusal::NoPlace);

    // Before the first note of a tuplet is before the tuplet.
    toggle(&mut session, &[first]);
    assert_eq!(head(&session, 0, 0), first);
    assert_eq!(events(&session, 0)[0].duration().tuplet(), None);
    assert!(events(&session, 0)[1].duration().tuplet().is_some());
}

#[test]
fn toggle_in_voice_two_leaves_voice_one() {
    let font = font_or_skip!();
    let mut score = scored(vec![four()]);
    let mut lower = Voice::new(2);
    lower.events = vec![quarter(Step::A), quarter(Step::B), rest_of(NoteValue::Half)];
    score.parts[0].staves[0].measures[0].voices.push(lower);
    score.assign_ids();
    let mut session = opened(score, font);
    let upper = events(&session, 0).to_vec();
    let lower = |session: &Session| {
        session.score().parts[0].staves[0].measures[0].voices[1]
            .events
            .clone()
    };
    let Event::Chord(first) = &lower(&session)[0] else {
        panic!("a note");
    };
    let a = first.notes[0].id;

    toggle(&mut session, &[a]);

    assert_eq!(events(&session, 0), upper);
    let Event::Chord(led_to) = &lower(&session)[0] else {
        panic!("a note");
    };
    assert_eq!(graces(led_to), [(Step::A, NoteValue::Eighth, true)]);

    toggle(&mut session, &[a]);

    assert_eq!(events(&session, 0), upper);
    assert_eq!(
        shape(&lower(&session))[..2],
        [
            (Some(Step::A), NoteValue::Eighth),
            (Some(Step::B), NoteValue::Quarter),
        ]
    );
}

#[test]
fn stroke_goes_on_and_off() {
    let font = font_or_skip!();
    let run = vec![
        grace(Step::D, NoteValue::Eighth, true),
        grace(Step::E, NoteValue::Eighth, false),
    ];
    let mut session = opened(
        scored(vec![vec![
            graced(quarter(Step::C), run),
            rest_of(NoteValue::Quarter),
            rest_of(NoteValue::Half),
        ]]),
        font,
    );
    let ids = [0, 1].map(|index| grace_head(&session, 0, 0, index));
    let strokes = |session: &Session| {
        chord(session, 0, 0)
            .graces
            .iter()
            .map(|grace| grace.slash)
            .collect::<Vec<_>>()
    };
    assert!(!session.marked(&ids).grace_slash, "one has no stroke");
    assert!(session.marked(&ids[..1]).grace_slash);

    // On where one is without.
    let commands = session.grace_slash(&ids).expect("something to change");
    applied(&mut session, commands);
    assert_eq!(strokes(&session), [true, true]);
    assert!(session.marked(&ids).grace_slash);

    let commands = session.grace_slash(&ids).expect("something to change");
    applied(&mut session, commands);
    assert_eq!(strokes(&session), [false, false]);
    assert!(!session.marked(&ids).grace_slash);

    let c = head(&session, 0, 0);
    assert!(!session.marked(&[c]).grace_slash);
    assert_eq!(session.grace_slash(&[c]), None);
}

#[test]
fn stroke_comes_back_when_one_is_left() {
    let font = font_or_skip!();
    let run = [Step::D, Step::E]
        .map(|step| grace(step, NoteValue::Eighth, false))
        .to_vec();
    let mut chords = grace(Step::F, NoteValue::Eighth, false);
    chords.notes.push(Note::new(Pitch::new(Step::A, 0, 4)));
    let mut session = opened(
        scored(vec![vec![
            graced(quarter(Step::C), run),
            graced(quarter(Step::B), vec![chords]),
            graced(
                quarter(Step::G),
                vec![
                    grace(Step::D, NoteValue::Quarter, false),
                    grace(Step::E, NoteValue::Eighth, false),
                ],
            ),
            rest_of(NoteValue::Quarter),
        ]]),
        font,
    );
    let delete = |session: &mut Session, id: Id| {
        let commands = session.deletion(&[id]).expect("Delete takes it");
        applied(session, commands);
    };

    let d = grace_head(&session, 0, 0, 0);
    delete(&mut session, d);
    assert_eq!(
        graces(chord(&session, 0, 0)),
        [(Step::E, NoteValue::Eighth, true)]
    );

    // A note off a grace chord leaves the number of graces and the stroke.
    let f = grace_head(&session, 0, 1, 0);
    delete(&mut session, f);
    assert_eq!(
        graces(chord(&session, 0, 1)),
        [(Step::A, NoteValue::Eighth, false)]
    );

    // A quarter left alone has no flag to strike through.
    let e = grace_head(&session, 0, 2, 1);
    delete(&mut session, e);
    assert_eq!(
        graces(chord(&session, 0, 2)),
        [(Step::D, NoteValue::Quarter, false)]
    );
}
