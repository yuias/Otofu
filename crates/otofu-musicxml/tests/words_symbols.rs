//! `<words>` that hold the dynamic letters of a music font, as MuseScore
//! writes them.

use otofu_format::SourceLayout;
use otofu_model::{DirectionKind, Placement, Score};
use otofu_musicxml::{parse_score, write_score};

fn score() -> Score {
    parse_score(include_str!("fixtures/words_music_characters.musicxml"))
        .expect("the fixture should be readable")
}

/// The directions of measure `number`, each with the event that holds it.
fn marks(score: &Score, number: usize) -> Vec<(usize, DirectionKind)> {
    score.parts[0].staves[0].measures[number - 1].voices[0]
        .events
        .iter()
        .enumerate()
        .flat_map(|(index, event)| {
            event
                .directions()
                .iter()
                .map(move |direction| (index, direction.kind.clone()))
        })
        .collect()
}

fn dynamic(event: usize, text: &str) -> (usize, DirectionKind) {
    (event, DirectionKind::Dynamic(text.to_owned()))
}

fn words(event: usize, text: &str, bold: bool) -> (usize, DirectionKind) {
    (
        event,
        DirectionKind::Words {
            text: text.to_owned(),
            italic: true,
            bold,
            size: None,
        },
    )
}

#[test]
fn glyphs_that_spell_a_dynamic_read_as_one_with_the_words_beside_it() {
    let score = score();
    assert_eq!(marks(&score, 1), [dynamic(0, "fp")]);
    assert_eq!(marks(&score, 2), [dynamic(0, "p cresc.")]);
}

#[test]
fn glyphs_and_a_dynamic_at_one_moment_make_one_mark() {
    let score = score();
    assert_eq!(marks(&score, 3), [dynamic(0, "p cresc.")]);
    assert_eq!(marks(&score, 4), [dynamic(0, "fp")]);
    assert_eq!(marks(&score, 5), [dynamic(0, "( ff )")]);
    assert_eq!(marks(&score, 10), [dynamic(0, "p dolce")]);
}

/// The dynamic keeps the moment the source sounds it at.
#[test]
fn words_moved_onto_the_same_dynamic_of_a_later_note_join_it() {
    let score = score();
    assert_eq!(marks(&score, 6), [dynamic(1, "p cresc.")]);
}

#[test]
fn dynamics_in_two_places_stay_two() {
    let score = score();
    assert_eq!(marks(&score, 7), [dynamic(0, "p cresc."), dynamic(1, "p")]);
    assert_eq!(marks(&score, 8), [dynamic(0, "p"), dynamic(1, "f")]);
    let sides: Vec<_> = score.parts[0].staves[0].measures[8].voices[0].events[0]
        .directions()
        .iter()
        .map(|direction| direction.placement)
        .collect();
    assert_eq!(sides, [Some(Placement::Above), Some(Placement::Below)]);
}

#[test]
fn other_music_characters_stay_words_as_written() {
    let score = score();
    assert_eq!(
        marks(&score, 11),
        [
            words(0, "\u{E521}", false),
            words(1, "\u{E1D5} = 120", false)
        ]
    );
    assert_eq!(
        marks(&score, 12),
        [words(0, "\u{E520}", true), words(1, "\u{E540}", false)]
    );
}

#[test]
fn a_dynamic_read_from_glyphs_is_written_as_a_dynamic() {
    let written = write_score(&score(), &SourceLayout::default());
    assert!(
        written.contains("<fp />") || written.contains("<fp/>"),
        "{written}"
    );
    assert!(written.contains("<other-dynamics>p cresc.</other-dynamics>"));
    assert!(written.contains("\u{E1D5} = 120"));

    let again = parse_score(&written).expect("the export should be readable");
    let score = score();
    for number in 1..=12 {
        assert_eq!(marks(&again, number), marks(&score, number), "bar {number}");
    }
}
