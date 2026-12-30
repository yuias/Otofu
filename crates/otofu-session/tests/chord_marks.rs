//! Caesuras, ornaments, arpeggios and tremolos put on the held chords.

use otofu_document::Document;
use otofu_engrave::EngraveOptions;
use otofu_engrave::layout::{Attached, Source};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BeamAction, Blank, BreathShape, CaesuraShape, Chord,
    Duration, Event, Grace, Id, NoteValue, Ornament, OrnamentKind, Pitch, Placement, Rest,
    RollDirection, Score, Spanner, SpannerKind, Step, TREMOLO_PAIR_RATIO, Tremolo, TupletRatio,
};
use otofu_session::{ChordMark, Session};

macro_rules! font_or_skip {
    () => {
        match otofu_font::assets_dir() {
            Some(assets) => SmuflFont::load_bravura(&assets).expect("unreadable assets"),
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

fn chord(steps: &[Step]) -> Chord {
    let quarter = Duration::new(NoteValue::Quarter);
    let mut chord = Chord::single(Pitch::new(steps[0], 0, 4), quarter);
    for &step in &steps[1..] {
        let more = Chord::single(Pitch::new(step, 0, 4), quarter);
        chord.notes.extend(more.notes);
    }
    chord
}

fn single() -> Event {
    Event::Chord(chord(&[Step::C]))
}

fn triad() -> Event {
    Event::Chord(chord(&[Step::C, Step::E, Step::G]))
}

/// One bar on a treble staff holding `events`.
fn scored(events: Vec<Event>) -> Score {
    let mut score = Score::blank(&Blank {
        measures: 1,
        ..Blank::default()
    });
    score.parts[0].staves[0].measures[0].voices[0].events = events;
    score.assign_ids();
    score
}

fn opened(score: Score, font: SmuflFont) -> Session {
    Session::open(
        Document::new(score, EngraveOptions::default()),
        font,
        Box::new(NominalText),
    )
}

fn events(score: &Score) -> &[Event] {
    &score.parts[0].staves[0].measures[0].voices[0].events
}

fn ids(session: &Session) -> Vec<Id> {
    events(session.score()).iter().map(Event::id).collect()
}

fn chord_at(session: &Session, index: usize) -> &Chord {
    match &events(session.score())[index] {
        Event::Chord(chord) => chord,
        Event::Rest(_) => panic!("expected a chord"),
    }
}

/// The score as saved, ids included.
fn saved(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score")
}

fn toggle(session: &mut Session, held: &[Id], mark: ChordMark) -> usize {
    let commands = session.chord_mark_toggle(held, mark).expect("a change");
    let count = commands.len();
    session.apply(commands).expect("the batch applies");
    count
}

fn sign(session: &mut Session, held: &[Source], accidental: Accidental) {
    let commands = session.ornament_sign(held, accidental).expect("a change");
    session.apply(commands).expect("the batch applies");
}

fn ticked(session: &Session, held: &[Id]) -> Vec<ChordMark> {
    session.marked(held).chord_marks
}

fn has(chord: &Chord, mark: ChordMark) -> bool {
    match mark {
        ChordMark::Caesura => chord
            .articulations
            .contains(&Articulation::Caesura(CaesuraShape::Normal)),
        ChordMark::Ornament(kind) => chord.ornament == Some(Ornament::new(kind)),
        ChordMark::Arpeggio(arpeggio) => chord.arpeggio == Some(arpeggio),
        ChordMark::Tremolo(strokes) => chord.tremolo == Some(Tremolo::single(strokes)),
    }
}

const ROLLED: Arpeggio = Arpeggio::Rolled { direction: None };

fn all_marks() -> Vec<ChordMark> {
    let mut marks = vec![ChordMark::Caesura];
    marks.extend(
        [
            OrnamentKind::Trill,
            OrnamentKind::InvertedMordent,
            OrnamentKind::Mordent,
            OrnamentKind::Turn,
            OrnamentKind::InvertedTurn,
            OrnamentKind::DelayedTurn,
        ]
        .map(ChordMark::Ornament),
    );
    marks.extend(
        [
            ROLLED,
            Arpeggio::Rolled {
                direction: Some(RollDirection::Up),
            },
            Arpeggio::Rolled {
                direction: Some(RollDirection::Down),
            },
            Arpeggio::Together,
        ]
        .map(ChordMark::Arpeggio),
    );
    marks.extend([1, 2, 3].map(ChordMark::Tremolo));
    marks
}

#[test]
fn mark_goes_on_every_held_chord_then_off() {
    let font = font_or_skip!();
    let rest = Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
    let mut session = opened(scored(vec![triad(), triad(), rest]), font);
    let held = ids(&session);
    for mark in all_marks() {
        let before = saved(&session);
        // The second chord already has it, so only the first is written to.
        toggle(&mut session, &held[1..2], mark);
        assert_eq!(ticked(&session, &held[..2]), [], "{mark:?}");
        assert_eq!(toggle(&mut session, &held, mark), 1, "{mark:?}");
        for index in 0..2 {
            assert!(has(chord_at(&session, index), mark), "{mark:?}");
        }
        assert_eq!(ticked(&session, &held), [mark]);

        let on = saved(&session);
        assert_eq!(toggle(&mut session, &held, mark), 2, "{mark:?}");
        for index in 0..2 {
            assert!(!has(chord_at(&session, index), mark), "{mark:?}");
        }
        assert_eq!(ticked(&session, &held), []);

        session.undo().expect("one step off");
        assert_eq!(saved(&session), on);
        session.undo().expect("one step on");
        session.undo().expect("one step on the second chord");
        assert_eq!(saved(&session), before, "{mark:?}");

        assert_eq!(session.chord_mark_toggle(&held[2..], mark), None, "a rest");
        assert_eq!(session.chord_mark_toggle(&[], mark), None);
    }
}

#[test]
fn mark_caesura_and_breath_replace_each_other() {
    let font = font_or_skip!();
    let comma = Articulation::BreathMark(BreathShape::Comma);
    let caesura = Articulation::Caesura(CaesuraShape::Normal);
    let mut breathing = chord(&[Step::C]);
    breathing.articulations = vec![Articulation::Staccato, comma];
    let mut stopped = chord(&[Step::D]);
    stopped.articulations = vec![Articulation::Caesura(CaesuraShape::Short)];
    let mut session = opened(
        scored(vec![Event::Chord(breathing), Event::Chord(stopped)]),
        font,
    );
    let held = ids(&session);
    let before = saved(&session);

    // An imported caesura of another shape counts as one and keeps its shape.
    assert_eq!(toggle(&mut session, &held, ChordMark::Caesura), 1);
    assert_eq!(
        chord_at(&session, 0).articulations,
        [Articulation::Staccato, caesura]
    );
    assert_eq!(ticked(&session, &held), [ChordMark::Caesura]);
    assert!(!session.marked(&held).breath);

    let commands = session.breath_toggle(&held).expect("both take a comma");
    session.apply(commands).expect("the batch applies");
    assert_eq!(
        chord_at(&session, 0).articulations,
        [Articulation::Staccato, comma]
    );
    assert_eq!(chord_at(&session, 1).articulations, [comma]);
    assert_eq!(ticked(&session, &held), []);
    assert!(session.marked(&held).breath);

    session.undo().expect("one step");
    session.undo().expect("one step");
    assert_eq!(saved(&session), before);

    toggle(&mut session, &held[1..], ChordMark::Caesura);
    assert_eq!(chord_at(&session, 1).articulations, []);
}

#[test]
fn mark_ornament_of_another_kind_keeps_its_sign() {
    let font = font_or_skip!();
    let mut trilled = chord(&[Step::C]);
    let trill = Ornament {
        placement: Some(Placement::Below),
        accidental_above: Some(Accidental::Flat),
        accidental_below: Some(Accidental::Sharp),
        ..Ornament::new(OrnamentKind::Trill)
    };
    trilled.ornament = Some(trill);
    let mut session = opened(scored(vec![Event::Chord(trilled), single()]), font);
    let held = ids(&session);
    let before = saved(&session);

    let turn = ChordMark::Ornament(OrnamentKind::Turn);
    assert_eq!(toggle(&mut session, &held, turn), 2);
    assert_eq!(
        chord_at(&session, 0).ornament,
        Some(Ornament {
            kind: OrnamentKind::Turn,
            ..trill
        })
    );
    assert_eq!(
        chord_at(&session, 1).ornament,
        Some(Ornament::new(OrnamentKind::Turn))
    );
    assert_eq!(ticked(&session, &held), [turn]);
    session.undo().expect("one step");
    assert_eq!(saved(&session), before);
}

#[test]
fn mark_arpeggio_skips_single_notes() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![single(), triad()]), font);
    let held = ids(&session);
    let rolled = ChordMark::Arpeggio(ROLLED);

    assert!(!session.marked(&held[..1]).arpeggio);
    assert!(session.marked(&held).arpeggio);
    assert_eq!(session.chord_mark_toggle(&held[..1], rolled), None);

    assert_eq!(toggle(&mut session, &held, rolled), 1);
    assert_eq!(chord_at(&session, 0).arpeggio, None);
    assert_eq!(chord_at(&session, 1).arpeggio, Some(ROLLED));
    assert_eq!(ticked(&session, &held), [rolled]);
    assert_eq!(ticked(&session, &held[..1]), []);

    let notes: Vec<Id> = chord_at(&session, 1)
        .notes
        .iter()
        .map(|note| note.id)
        .collect();
    let bracket = ChordMark::Arpeggio(Arpeggio::Together);
    let commands = session
        .chord_mark_toggle(&notes, bracket)
        .expect("a change");
    assert_eq!(commands.len(), 1);
    toggle(&mut session, &held, bracket);
    assert_eq!(chord_at(&session, 1).arpeggio, Some(Arpeggio::Together));
    assert_eq!(ticked(&session, &held), [bracket]);
    toggle(&mut session, &held, bracket);
    assert_eq!(chord_at(&session, 1).arpeggio, None);
}

#[test]
fn mark_tremolo_leaves_a_pair_alone() {
    let font = font_or_skip!();
    let mut half = chord(&[Step::C]);
    half.duration = Duration::new(NoteValue::Quarter).with_tuplet(TREMOLO_PAIR_RATIO);
    let mut first = half.clone();
    first.tremolo = Some(Tremolo::alternating(3));
    let pair = vec![Event::Chord(first), Event::Chord(half), single()];
    let mut session = opened(scored(pair), font);
    let held = ids(&session);
    let tremolo = ChordMark::Tremolo(3);

    assert_eq!(session.chord_mark_toggle(&held[..2], tremolo), None);
    assert_eq!(ticked(&session, &held[..2]), []);

    assert_eq!(toggle(&mut session, &held, tremolo), 1);
    assert_eq!(chord_at(&session, 0).tremolo, Some(Tremolo::alternating(3)));
    assert_eq!(chord_at(&session, 1).tremolo, None);
    assert_eq!(chord_at(&session, 2).tremolo, Some(Tremolo::single(3)));
    assert_eq!(ticked(&session, &held), [tremolo]);

    let one = ChordMark::Tremolo(1);
    assert_eq!(toggle(&mut session, &held, one), 1);
    assert_eq!(chord_at(&session, 0).tremolo, Some(Tremolo::alternating(3)));
    assert_eq!(chord_at(&session, 2).tremolo, Some(Tremolo::single(1)));
    assert_eq!(ticked(&session, &held), [one]);
}

#[test]
fn mark_sign_over_an_ornament_and_off() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![single(), single()]), font);
    let held = ids(&session);
    toggle(
        &mut session,
        &held,
        ChordMark::Ornament(OrnamentKind::Trill),
    );
    let picks: Vec<Source> = held
        .iter()
        .map(|&id| Source::attached(id, Attached::Ornament, 0))
        .collect();
    let plain = saved(&session);
    let signs = |session: &Session| {
        [0, 1].map(|index| {
            let ornament = chord_at(session, index).ornament.expect("an ornament");
            ornament.accidental_above
        })
    };

    sign(&mut session, &picks[..1], Accidental::Flat);
    assert_eq!(signs(&session), [Some(Accidental::Flat), None]);
    sign(&mut session, &picks, Accidental::Flat);
    assert_eq!(signs(&session), [Some(Accidental::Flat); 2]);
    sign(&mut session, &picks, Accidental::Sharp);
    assert_eq!(signs(&session), [Some(Accidental::Sharp); 2]);
    sign(&mut session, &picks, Accidental::Sharp);
    assert_eq!(signs(&session), [None; 2]);
    for _ in 0..4 {
        session.undo().expect("one step each");
    }
    assert_eq!(saved(&session), plain);

    // A note held beside the ornament leaves the key to the note.
    let mixed = [picks[0], Source::new(held[1])];
    assert_eq!(session.ornament_sign(&mixed, Accidental::Flat), None);
    assert_eq!(session.ornament_sign(&[], Accidental::Flat), None);
}

#[test]
fn mark_stays_picked_when_changed() {
    let font = font_or_skip!();
    let mut marked = chord(&[Step::C, Step::E]);
    marked.articulations = vec![Articulation::Caesura(CaesuraShape::Normal)];
    marked.ornament = Some(Ornament::new(OrnamentKind::Trill));
    marked.arpeggio = Some(ROLLED);
    marked.tremolo = Some(Tremolo::single(1));
    let session = opened(scored(vec![Event::Chord(marked)]), font);
    let held = ids(&session);
    let picks = [
        Source::attached(held[0], Attached::Articulation, 0),
        Source::attached(held[0], Attached::Ornament, 0),
        Source::attached(held[0], Attached::Arpeggio, 0),
        Source::attached(held[0], Attached::Tremolo, 0),
    ];
    let left = |mark| {
        let commands = session.chord_mark_toggle(&held, mark).expect("a change");
        session.still_picked(&picks, &commands)
    };
    let without = |gone: usize| {
        let mut left = picks.to_vec();
        left.remove(gone);
        left
    };

    assert_eq!(left(ChordMark::Ornament(OrnamentKind::Turn)), picks);
    assert_eq!(left(ChordMark::Arpeggio(Arpeggio::Together)), picks);
    assert_eq!(left(ChordMark::Tremolo(2)), picks);
    assert_eq!(left(ChordMark::Caesura), without(0));
    assert_eq!(left(ChordMark::Ornament(OrnamentKind::Trill)), without(1));
    assert_eq!(left(ChordMark::Arpeggio(ROLLED)), without(2));
    assert_eq!(left(ChordMark::Tremolo(1)), without(3));

    let breath = session.breath_toggle(&held).expect("a change");
    assert_eq!(session.still_picked(&picks, &breath), without(0));
    let commands = session
        .ornament_sign(&picks[1..2], Accidental::Flat)
        .expect("a change");
    assert_eq!(session.still_picked(&picks, &commands), picks);
}

#[test]
fn mark_comes_back_from_musicxml() {
    for marks in all_marks().chunks(4) {
        let font = font_or_skip!();
        let events = marks.iter().map(|_| triad()).collect();
        let mut session = opened(scored(events), font);
        let held = ids(&session);
        for (&id, &mark) in held.iter().zip(marks) {
            toggle(&mut session, &[id], mark);
            if matches!(mark, ChordMark::Ornament(_)) {
                sign(
                    &mut session,
                    &[Source::attached(id, Attached::Ornament, 0)],
                    Accidental::Flat,
                );
            }
        }

        let xml = otofu_musicxml::write_score(session.score(), &Default::default());
        let back = otofu_musicxml::parse_score(&xml).expect("what was written reads");
        for (index, (event, mark)) in self::events(&back).iter().zip(marks).enumerate() {
            let Event::Chord(read) = event else {
                panic!("expected a chord");
            };
            let put = chord_at(&session, index);
            assert_eq!(read.articulations, put.articulations, "{mark:?}");
            assert_eq!(read.ornament, put.ornament, "{mark:?}");
            assert_eq!(read.arpeggio, put.arpeggio, "{mark:?}");
            assert_eq!(read.tremolo, put.tremolo, "{mark:?}");
        }
    }
}

fn of(value: NoteValue) -> Event {
    Event::Chord(Chord::single(
        Pitch::new(Step::C, 0, 4),
        Duration::new(value),
    ))
}

fn pair_toggle(session: &mut Session, held: &[Id], strokes: u8) {
    let commands = session
        .tremolo_pair_toggle(held, strokes)
        .expect("a change");
    session.apply(commands).expect("the batch applies");
}

fn paired_strokes(session: &Session, index: usize) -> Option<u8> {
    let voice = &session.score().parts[0].staves[0].measures[0].voices[0];
    (voice.tremolo_pair_of(index) == Some((index, index + 1)))
        .then(|| chord_at(session, index).tremolo.map(|had| had.strokes))?
}

fn refused(session: &Session, held: &[Id]) -> bool {
    session.tremolo_pair_toggle(held, 1).is_none() && !session.marked(held).tremolo_pair
}

#[test]
fn a_tremolo_pair_is_made_of_two_chords() {
    let font = font_or_skip!();
    let dotted = Duration::dotted(NoteValue::Quarter, 1);
    let mut pair = [chord(&[Step::C]), chord(&[Step::E])];
    for (chord, beam) in pair.iter_mut().zip([BeamAction::Begin, BeamAction::End]) {
        chord.duration = dotted;
        chord.beams = vec![beam];
        chord.articulations = vec![Articulation::Staccato];
    }
    // A single tremolo gives way to the one between the two.
    pair[1].tremolo = Some(Tremolo::single(1));
    let events = pair.map(Event::Chord).to_vec();
    let mut session = opened(scored(events), font);
    let held = ids(&session);
    let before = saved(&session);
    assert!(session.marked(&held).tremolo_pair);
    assert_eq!(session.marked(&held).tremolo_pair_strokes, None);

    pair_toggle(&mut session, &held, 2);

    let both = Duration::dotted(NoteValue::Half, 1).with_tuplet(TREMOLO_PAIR_RATIO);
    for (index, beam) in [BeamAction::Begin, BeamAction::End].into_iter().enumerate() {
        assert_eq!(chord_at(&session, index).duration, both);
        assert_eq!(chord_at(&session, index).beams, [beam]);
        assert_eq!(
            chord_at(&session, index).articulations,
            [Articulation::Staccato]
        );
    }
    assert_eq!(paired_strokes(&session, 0), Some(2));
    assert_eq!(chord_at(&session, 1).tremolo, None);
    assert_eq!(session.marked(&held).tremolo_pair_strokes, Some(2));
    session.undo().expect("one step");
    assert_eq!(saved(&session), before);
}

#[test]
fn a_tremolo_pair_takes_other_strokes() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![single(), single()]), font);
    let held = ids(&session);
    pair_toggle(&mut session, &held, 1);
    let written = chord_at(&session, 0).duration;

    pair_toggle(&mut session, &held, 3);

    assert_eq!(paired_strokes(&session, 0), Some(3));
    assert_eq!(chord_at(&session, 0).duration, written);
}

#[test]
fn a_tremolo_pair_taken_off_gives_the_values_back() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![single(), single()]), font);
    let held = ids(&session);
    let before = saved(&session);
    pair_toggle(&mut session, &held, 3);

    pair_toggle(&mut session, &held, 3);

    assert_eq!(saved(&session), before);
}

#[test]
fn one_chord_of_a_tremolo_pair_stands_for_both() {
    let font = font_or_skip!();
    let mut session = opened(scored(vec![single(), single()]), font);
    let held = ids(&session);
    let before = saved(&session);
    pair_toggle(&mut session, &held, 1);

    pair_toggle(&mut session, &held[1..], 2);
    assert_eq!(paired_strokes(&session, 0), Some(2));

    pair_toggle(&mut session, &held[..1], 2);
    assert_eq!(saved(&session), before);
}

#[test]
fn a_longer_selection_is_paired_from_its_start() {
    let font = font_or_skip!();
    let events = vec![single(), single(), single(), single()];
    let mut session = opened(scored(events), font);
    let held = ids(&session);
    assert!(refused(&session, &held[..3]), "one is left over");

    pair_toggle(&mut session, &held, 2);

    assert_eq!(paired_strokes(&session, 0), Some(2));
    assert_eq!(paired_strokes(&session, 2), Some(2));
}

#[test]
fn taking_off_a_bracketed_tremolo_pair_takes_the_bracket_too() {
    let font = font_or_skip!();
    let mut pair = [chord(&[Step::C]), chord(&[Step::E])];
    for chord in &mut pair {
        chord.duration = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
    }
    pair[0].tremolo = Some(Tremolo::alternating(3));
    pair[0].tuplet_start = true;
    pair[1].tuplet_stop = true;
    let mut session = opened(scored(pair.map(Event::Chord).to_vec()), font);
    let held = ids(&session);

    pair_toggle(&mut session, &held, 3);

    assert!(!chord_at(&session, 0).tuplet_start);
    assert!(!chord_at(&session, 1).tuplet_stop);
}

#[test]
fn a_tremolo_pair_needs_two_neighbours_of_one_plain_value() {
    let triplet = || {
        let mut chord = chord(&[Step::C]);
        chord.duration = Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2));
        Event::Chord(chord)
    };
    let dotted = || {
        let mut chord = chord(&[Step::C]);
        chord.duration = Duration::dotted(NoteValue::Quarter, 1);
        Event::Chord(chord)
    };
    let rest = Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
    let cases: [(&str, Vec<Event>, &[usize]); 8] = [
        ("one chord", vec![single(), single()], &[0]),
        ("apart", vec![single(), single(), single()], &[0, 2]),
        ("two values", vec![single(), of(NoteValue::Half)], &[0, 1]),
        ("a dot", vec![single(), dotted()], &[0, 1]),
        ("a rest", vec![single(), rest.clone()], &[0, 1]),
        ("a rest beside", vec![single(), single(), rest], &[0, 1, 2]),
        ("a tuplet", vec![triplet(), triplet()], &[0, 1]),
        (
            "no longer value",
            vec![of(NoteValue::Maxima), of(NoteValue::Maxima)],
            &[0, 1],
        ),
    ];
    for (name, events, held) in cases {
        let font = font_or_skip!();
        let session = opened(scored(events), font);
        let all = ids(&session);
        let held: Vec<Id> = held.iter().map(|&index| all[index]).collect();
        assert!(refused(&session, &held), "{name}");
    }
}

#[test]
fn a_tied_note_is_in_no_tremolo_pair() {
    let font = font_or_skip!();
    let mut score = scored(vec![single(), single(), single()]);
    let note = |index: usize| match &events(&score)[index] {
        Event::Chord(chord) => chord.notes[0].id,
        Event::Rest(_) => panic!("expected a chord"),
    };
    let tie = Spanner::new(SpannerKind::Tie, note(1), note(2));
    score.parts[0].spanners.push(tie);
    score.assign_ids();
    let session = opened(score, font);
    let held = ids(&session);

    assert!(refused(&session, &held[..2]));
}

#[test]
fn a_grace_is_in_no_tremolo_pair() {
    let font = font_or_skip!();
    let mut first = chord(&[Step::C]);
    first.graces = vec![Grace::single(Pitch::new(Step::D, 0, 4), NoteValue::Eighth)];
    let session = opened(scored(vec![Event::Chord(first), single()]), font);
    let mut held = ids(&session);
    assert!(!refused(&session, &held), "its chords can be");
    held.push(chord_at(&session, 0).graces[0].id);

    assert!(refused(&session, &held));
}

#[test]
fn a_tremolo_pair_stays_in_one_voice_and_bar() {
    let font = font_or_skip!();
    let mut score = Score::blank(&Blank {
        measures: 2,
        ..Blank::default()
    });
    let measures = &mut score.parts[0].staves[0].measures;
    let mut second = measures[0].voices[0].clone();
    second.number = 2;
    second.events = vec![single()];
    measures[0].voices[0].events = vec![single()];
    measures[0].voices.push(second);
    measures[1].voices[0].events = vec![single()];
    score.assign_ids();
    let first = |measure: usize, voice: usize| {
        score.parts[0].staves[0].measures[measure].voices[voice].events[0].id()
    };
    let (here, other_voice, other_bar) = (first(0, 0), first(0, 1), first(1, 0));
    let session = opened(score, font);

    assert!(refused(&session, &[here, other_voice]));
    assert!(refused(&session, &[here, other_bar]));
}

#[test]
fn a_tremolo_pair_is_not_made_of_sixteenths() {
    let font = font_or_skip!();
    let pair = [chord(&[Step::C]), chord(&[Step::E])].map(|mut chord| {
        chord.duration = Duration::new(NoteValue::Sixteenth);
        Event::Chord(chord)
    });
    let session = opened(scored(pair.to_vec()), font);
    assert!(refused(&session, &ids(&session)));
}
