//! Finding the notes one tuplet covers.
//!
//! The ratio a note was written under is not enough to recover a tuplet: two
//! triplets in a row share a ratio but are two brackets, not one. The
//! boundaries the source recorded are therefore what delimits a group, and the
//! ratio only says what number to print.

use otofu_model::{Event, TupletRatio, TupletStyle, Voice};

/// A run of consecutive events written under one tuplet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// Indices into the voice's events, in order; always at least two.
    pub events: Vec<usize>,
    pub ratio: TupletRatio,
    /// How the tuplet is printed, as the event that opens it says.
    pub style: TupletStyle,
}

/// Whether a tuplet opens at this event.
fn starts(event: &Event) -> bool {
    match event {
        Event::Chord(chord) => chord.tuplet_start,
        Event::Rest(rest) => rest.tuplet_start,
    }
}

/// How the tuplet that opens at this event is printed.
fn style(event: &Event) -> TupletStyle {
    match event {
        Event::Chord(chord) => chord.tuplet_style,
        Event::Rest(rest) => rest.tuplet_style,
    }
}

/// Whether a tuplet closes at this event.
fn stops(event: &Event) -> bool {
    match event {
        Event::Chord(chord) => chord.tuplet_stop,
        Event::Rest(rest) => rest.tuplet_stop,
    }
}

fn ratio(event: &Event) -> Option<TupletRatio> {
    event.duration().tuplet()
}

/// Whether every event of a run is a hidden chord or an invisible rest, so
/// nothing in it is ever drawn. Such a tuplet gets no bracket and no number:
/// there is nothing left on the page for either to point at.
fn all_hidden(voice: &Voice, events: &[usize]) -> bool {
    events.iter().all(|&index| match &voice.events[index] {
        Event::Chord(chord) => chord.is_hidden(),
        Event::Rest(rest) => !rest.visible,
    })
}

/// Collects the tuplets of one voice.
///
/// Nesting is not supported: an inner tuplet's marks would close the outer one
/// early. Nested tuplets are rare enough that reading them wrongly is better
/// than not reading the common case at all, and the group still spans real
/// notes.
pub fn groups(voice: &Voice) -> Vec<Group> {
    let mut groups = Vec::new();
    let mut open: Option<(Vec<usize>, TupletRatio, TupletStyle)> = None;

    for (index, event) in voice.events.iter().enumerate() {
        if open.is_none() && starts(event) {
            let Some(ratio) = ratio(event) else { continue };
            open = Some((Vec::new(), ratio, style(event)));
        }
        let Some((events, ..)) = open.as_mut() else {
            continue;
        };
        events.push(index);
        if stops(event) {
            let (events, ratio, style) = open.take().expect("a group was open");
            if events.len() >= 2 && !is_tremolo_pair(voice, &events) && !all_hidden(voice, &events)
            {
                groups.push(Group {
                    events,
                    ratio,
                    style,
                });
            }
        }
    }
    // A tuplet left open at the end of the measure is still worth drawing.
    if let Some((events, ratio, style)) = open
        && events.len() >= 2
        && !is_tremolo_pair(voice, &events)
        && !all_hidden(voice, &events)
    {
        groups.push(Group {
            events,
            ratio,
            style,
        });
    }
    groups
}

/// Whether `events` is exactly the two chords of a well-formed two-chord
/// tremolo: its ratio exists only to give the chords their sounding length,
/// so the pair draws no bracket or number even when the source wrote
/// `<tuplet>` notations on it.
fn is_tremolo_pair(voice: &Voice, events: &[usize]) -> bool {
    let [first, second] = events else {
        return false;
    };
    voice.tremolo_pair_of(*first) == Some((*first, *second))
}

#[cfg(test)]
mod tests {
    use super::*;
    use otofu_model::{
        Chord, Duration, NoteValue, Pitch, Rest, Step, TREMOLO_PAIR_RATIO, Tremolo, TupletBracket,
        TupletNumber,
    };

    fn triplet_note(start: bool, stop: bool) -> Event {
        let mut chord = Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2)),
        );
        chord.tuplet_start = start;
        chord.tuplet_stop = stop;
        Event::Chord(chord)
    }

    fn plain() -> Event {
        Event::Chord(Chord::single(
            Pitch::new(Step::C, 0, 5),
            Duration::new(NoteValue::Quarter),
        ))
    }

    #[test]
    fn a_marked_run_becomes_one_group() {
        let voice = Voice {
            number: 1,
            events: vec![
                triplet_note(true, false),
                triplet_note(false, false),
                triplet_note(false, true),
            ],
        };
        let groups = groups(&voice);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].events, vec![0, 1, 2]);
        assert_eq!(groups[0].ratio, TupletRatio::new(3, 2));
    }

    #[test]
    fn two_triplets_in_a_row_stay_apart() {
        let voice = Voice {
            number: 1,
            events: vec![
                triplet_note(true, false),
                triplet_note(false, false),
                triplet_note(false, true),
                triplet_note(true, false),
                triplet_note(false, false),
                triplet_note(false, true),
            ],
        };
        let groups = groups(&voice);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].events, vec![3, 4, 5]);
    }

    #[test]
    fn a_tremolo_pair_is_not_a_tuplet() {
        // A source that writes `<tuplet>` on a pair it also marks as a
        // two-chord tremolo still draws no bracket: the ratio only carries
        // the sounding length.
        let half = || Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
        let mut first = Chord::single(Pitch::new(Step::C, 0, 5), half());
        first.tremolo = Some(Tremolo::alternating(3));
        first.tuplet_start = true;
        let mut second = Chord::single(Pitch::new(Step::E, 0, 5), half());
        second.tuplet_stop = true;
        let voice = Voice {
            number: 1,
            events: vec![Event::Chord(first), Event::Chord(second)],
        };
        assert!(groups(&voice).is_empty());
    }

    #[test]
    fn a_voice_with_no_marks_yields_nothing() {
        let voice = Voice {
            number: 1,
            events: vec![plain(), plain()],
        };
        assert!(groups(&voice).is_empty());
    }

    #[test]
    fn a_tuplet_of_only_hidden_chords_draws_no_bracket() {
        // Nothing in the run is ever drawn, so neither is the bracket or the
        // number over it — there is nothing left on the page to point at.
        let mut first = triplet_note(true, false);
        let Event::Chord(chord) = &mut first else {
            unreachable!()
        };
        chord.notes[0].visible = false;
        let mut second = triplet_note(false, true);
        let Event::Chord(chord) = &mut second else {
            unreachable!()
        };
        chord.notes[0].visible = false;
        let voice = Voice {
            number: 1,
            events: vec![first, second],
        };
        assert!(groups(&voice).is_empty());
    }

    #[test]
    fn a_group_carries_the_style_of_its_first_event() {
        let hidden = TupletStyle {
            number: TupletNumber::Hidden,
            bracket: TupletBracket::Hidden,
            placement: None,
        };
        let forced = TupletStyle {
            number: TupletNumber::Actual,
            bracket: TupletBracket::Shown,
            placement: None,
        };
        let mut first = triplet_note(true, false);
        let mut last = triplet_note(false, true);
        // The closing note's style is not read: only the opening one says how
        // the tuplet is printed.
        let (Event::Chord(first_chord), Event::Chord(last_chord)) = (&mut first, &mut last) else {
            unreachable!()
        };
        first_chord.tuplet_style = hidden;
        last_chord.tuplet_style = forced;
        let voice = Voice {
            number: 1,
            events: vec![first, triplet_note(false, false), last],
        };
        let found = groups(&voice);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].style, hidden);

        let mut opening_rest =
            Rest::new(Duration::new(NoteValue::Eighth).with_tuplet(TupletRatio::new(3, 2)));
        opening_rest.tuplet_start = true;
        opening_rest.tuplet_style = forced;
        let voice = Voice {
            number: 1,
            events: vec![
                Event::Rest(opening_rest),
                triplet_note(false, false),
                triplet_note(false, true),
            ],
        };
        assert_eq!(groups(&voice)[0].style, forced);
        assert_eq!(
            groups(&Voice {
                number: 1,
                events: vec![
                    triplet_note(true, false),
                    triplet_note(false, false),
                    triplet_note(false, true),
                ],
            })[0]
                .style,
            TupletStyle::default()
        );
    }
}
