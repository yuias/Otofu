use crate::drums;
use crate::form::{self, Body, Head, Length, Mark, SignMark, Token};
use otofu_model::{Clef, Pitch, Step, TupletRatio};

/// What a token is, which decides whether it can be an event already there.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Sort {
    Notes,
    Rest,
    Space,
    Unwritable,
}

/// A token of a voice line with what it takes from those before it said, so
/// that two that mean the same are equal.
#[derive(Clone, PartialEq)]
pub(super) struct Flat {
    /// The clefs written before it.
    pub(super) clefs: Vec<Clef>,
    /// The tuplet it is in, and whether it is the first and the last of it.
    pub(super) tuplet: Option<(TupletRatio, bool, bool)>,
    pub(super) sort: Sort,
    pub(super) length: Option<Length>,
    /// From the lowest up, each with whether it is tied.
    pub(super) heads: Vec<Head>,
    pub(super) marks: Vec<Mark>,
    pub(super) graces: Vec<Grace>,
}

#[derive(Clone, PartialEq)]
pub(super) struct Grace {
    pub(super) slash: bool,
    pub(super) length: Option<Length>,
    pub(super) heads: Vec<Head>,
    pub(super) marks: Vec<Mark>,
}

/// The heads from the lowest up, with a tie of the whole chord put on each.
fn normal(heads: &[Head], marks: &[Mark]) -> (Vec<Head>, Vec<Mark>) {
    let mut heads = heads.to_vec();
    heads.sort_by_key(|head| drums::order((head.pitch, head.drum)));
    let mut marks = marks.to_vec();
    if marks.contains(&Mark::Tie) && !heads.is_empty() {
        heads.iter_mut().for_each(|head| head.tie = true);
        marks.retain(|mark| *mark != Mark::Tie);
    }
    // Words keep their order, in which they are stacked.
    marks.sort_by_key(|mark| (!is_word(mark)).then(|| mark.to_string()));
    (heads, marks)
}

/// The events of a line, and the clefs after the last.
pub(super) fn flatten(tokens: &[Token]) -> (Vec<Flat>, Vec<Clef>) {
    fn walk(
        tokens: &[Token],
        ratio: Option<TupletRatio>,
        value: &mut Option<Length>,
        clefs: &mut Vec<Clef>,
        flats: &mut Vec<Flat>,
    ) {
        for token in tokens {
            let event = match token {
                Token::Clef(clef) => {
                    clefs.push(*clef);
                    continue;
                }
                Token::Tuplet { ratio, events } => {
                    let first = flats.len();
                    walk(events, Some(*ratio), value, clefs, flats);
                    let count = flats.len();
                    for (at, flat) in flats.iter_mut().enumerate().skip(first) {
                        if let Some(tuplet) = &mut flat.tuplet {
                            tuplet.1 |= at == first;
                            tuplet.2 |= at + 1 == count;
                        }
                    }
                    continue;
                }
                Token::Event(event) => event,
            };
            let length = event.length.or(*value);
            *value = length.filter(|length| matches!(length, Length::Value { .. }));
            let mut graces = Vec::new();
            for group in &event.graces {
                let mut carried = None;
                for note in &group.notes {
                    carried = note.length.or(carried);
                    let Body::Notes(heads) = &note.body else {
                        continue;
                    };
                    let (heads, marks) = normal(heads, &note.marks);
                    graces.push(Grace {
                        slash: group.slash,
                        length: carried,
                        heads,
                        marks,
                    });
                }
            }
            let (sort, heads) = match &event.body {
                Body::Notes(heads) => (Sort::Notes, heads.as_slice()),
                Body::Rest => (Sort::Rest, [].as_slice()),
                Body::Space => (Sort::Space, [].as_slice()),
                Body::Unwritable => (Sort::Unwritable, [].as_slice()),
            };
            let (heads, marks) = normal(heads, &event.marks);
            flats.push(Flat {
                clefs: std::mem::take(clefs),
                tuplet: ratio.map(|ratio| (ratio, false, false)),
                sort,
                length,
                heads,
                marks,
                graces,
            });
        }
    }
    let mut flats = Vec::new();
    let mut clefs = Vec::new();
    walk(tokens, None, &mut None, &mut clefs, &mut flats);
    (flats, clefs)
}

/// The tokens with a note in the place of each `x`, which takes the marks a
/// note does.
pub(super) fn stood_in(tokens: &[Token]) -> Vec<Token> {
    tokens
        .iter()
        .map(|token| match token {
            Token::Tuplet { ratio, events } => Token::Tuplet {
                ratio: *ratio,
                events: stood_in(events),
            },
            Token::Event(event) if event.body == Body::Unwritable => Token::Event(form::Event {
                body: Body::Notes(vec![Head {
                    pitch: Pitch::new(Step::C, 0, 4),
                    drum: None,
                    sign_named: None,
                    sign: SignMark::Needed,
                    tie: false,
                }]),
                ..event.clone()
            }),
            token => token.clone(),
        })
        .collect()
}

pub(super) fn is_word(mark: &Mark) -> bool {
    matches!(mark, Mark::Dynamic(_) | Mark::Text(_) | Mark::Tech(_))
}
