use super::StaffAt;
use crate::form::{ChordName, Item, StaffRef, Statement, Syllable, Token};
use crate::{place, show};
use otofu_model::Score;
use std::collections::HashMap;

/// What `show` writes of one bar.
#[derive(Default)]
pub(super) struct Shown {
    pub(super) items: Vec<Item>,
    /// By the voice's number in the text.
    pub(super) voices: HashMap<(StaffAt, u8), Vec<Token>>,
    pub(super) lyrics: HashMap<(StaffAt, u8, u8), Vec<Syllable>>,
    pub(super) chords: HashMap<StaffAt, Vec<ChordName>>,
    /// The comments on what the bar holds besides: the place and one thing.
    pub(super) also: Vec<(String, String)>,
}

pub(super) struct Written {
    /// The lines before the first bar.
    pub(super) header: Vec<Statement>,
    pub(super) bars: Vec<Shown>,
}

/// The whole score as `show` writes it, sorted by bar and line.
pub(super) fn read_shown(score: &Score) -> Written {
    let ids = place::part_ids(score);
    let at = |staff: &StaffRef| {
        let part = ids
            .iter()
            .position(|id| *id == staff.part)
            .expect("show names the parts there are");
        (part, staff.staff.map_or(0, |staff| staff - 1))
    };
    let mut written = Written {
        header: Vec::new(),
        bars: Vec::new(),
    };
    for line in show::script(score, 0..score.measure_count(), &[]).lines {
        if let Statement::Bar { items, .. } = line.statement {
            written.bars.push(Shown {
                items,
                ..Shown::default()
            });
            continue;
        }
        let Some(bar) = written.bars.last_mut() else {
            written.header.push(line.statement);
            continue;
        };
        match line.statement {
            Statement::Voice {
                staff,
                voice,
                events,
            } => {
                bar.voices.insert((at(&staff), voice), events);
            }
            Statement::Lyrics {
                staff,
                voice,
                verse,
                syllables,
            } => {
                bar.lyrics.insert((at(&staff), voice, verse), syllables);
            }
            Statement::Chords { staff, chords } => {
                bar.chords.insert(at(&staff), chords);
            }
            Statement::Comment(text) => {
                if let Some((place, what)) = text.split_once(" also has: ") {
                    bar.also.extend(
                        what.split(", ")
                            .map(|what| (place.to_string(), what.to_string())),
                    );
                }
            }
            _ => {}
        }
    }
    written
}
