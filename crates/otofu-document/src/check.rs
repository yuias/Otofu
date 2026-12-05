//! What a file could get wrong, where it is, and what is done about it.
//!
//! A score built by the importer or by an edit is correct by construction. One
//! read from a file is not: it may have been hand-edited, written by an older
//! build, or truncated. This is the boundary where that is caught, rather than
//! the engraver, which would meet the damage as a curve drawn to nowhere.
//!
//! Every problem is reported rather than the first, and each carries a JSON
//! Pointer into the document it was found in. That is only possible because the
//! file's shape is the model's shape: the path through the score *is* the path
//! through the file, so a report can hand back somewhere to look.

use std::collections::HashMap;
use std::fmt;

use otofu_model::{Event, EventAt, Id, Located, Score, SpannerKind};

/// Why a document could not be read.
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("the document is not valid JSON: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("the file is compressed but could not be decompressed: {0}")]
    Undecodable(String),
    #[error("the file is not text")]
    NotText,
    #[error("the file is not an Otofu document: it carries no format version")]
    NotADocument,
    /// `at` is a JSON Pointer into the document.
    #[error(
        "the document is format version {found}, newer than this build's {understood}, and what is at {} cannot be left out without losing the music around it",
        if .at.is_empty() { "/" } else { .at.as_str() }
    )]
    Unreadable {
        found: u32,
        understood: u32,
        at: String,
    },
    #[error("the document does not hold a usable score:\n{}", Problems(.0))]
    Invalid(Vec<Problem>),
}

/// One thing wrong with a score, and where it sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub at: Located,
    pub trouble: Trouble,
}

/// What kind of thing is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Something was never given an id. [`Id::UNASSIGNED`] is what a thing
    /// carries before a score adopts it, and nothing outside the model should
    /// ever see one.
    Unassigned,
    /// Two things answer to one id, which makes an edit land on whichever the
    /// score happens to reach first.
    RepeatedId { id: Id, first: Located },
    /// A curve ends on an id that names nothing.
    DanglingEnd { end: Id },
    /// A curve ends on the wrong sort of thing: a tie holds one note on into
    /// the next, and a slur draws a phrase over a run of chords.
    WrongEnd { end: Id, found: Located },
    /// A chord with nothing in it. `Chord::notes` promises at least one note,
    /// and a file is the only way that promise can arrive broken.
    EmptyChord,
}

impl fmt::Display for Problem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.trouble {
            Trouble::Unassigned => write!(out, "never given an id")?,
            Trouble::RepeatedId { id, first } => {
                write!(out, "shares id {} with {}", id.number(), pointer(first))?
            }
            Trouble::DanglingEnd { end } => {
                write!(out, "ends on id {}, which names nothing", end.number())?
            }
            Trouble::WrongEnd { end, found } => write!(
                out,
                "ends on id {} at {}, which is the wrong sort of thing",
                end.number(),
                pointer(found)
            )?,
            Trouble::EmptyChord => write!(out, "a chord with no notes in it")?,
        }
        write!(out, "\n  at {}", pointer(&self.at))
    }
}

/// Problems as a report, one per line.
struct Problems<'a>(&'a [Problem]);

impl fmt::Display for Problems<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for problem in self.0 {
            writeln!(out, "{problem}")?;
        }
        Ok(())
    }
}

/// Everything wrong with a score, in the order it is walked.
///
/// Answers an empty list for a score that is structurally sound. Soundness is
/// not correctness: a tie whose end resolves to a note the writer did not mean
/// is perfectly well formed, and nothing here can see it.
pub fn lint(score: &Score) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen: HashMap<Id, Located> = HashMap::new();

    for (id, at, empty) in places(score) {
        if empty {
            problems.push(Problem {
                at,
                trouble: Trouble::EmptyChord,
            });
        }
        if !id.is_assigned() {
            problems.push(Problem {
                at,
                trouble: Trouble::Unassigned,
            });
            continue;
        }
        match seen.get(&id) {
            Some(first) => problems.push(Problem {
                at,
                trouble: Trouble::RepeatedId { id, first: *first },
            }),
            None => {
                seen.insert(id, at);
            }
        }
    }

    for (part_index, part) in score.parts.iter().enumerate() {
        for (spanner_index, spanner) in part.spanners.iter().enumerate() {
            let at = Located::Spanner {
                part: part_index,
                spanner: spanner_index,
            };
            for end in [spanner.from, spanner.to] {
                let trouble = match seen.get(&end) {
                    None => Some(Trouble::DanglingEnd { end }),
                    Some(found) if !suits(spanner.kind, found) => {
                        Some(Trouble::WrongEnd { end, found: *found })
                    }
                    Some(_) => None,
                };
                if let Some(trouble) = trouble {
                    problems.push(Problem { at, trouble });
                }
            }
        }
    }
    problems
}

/// Whether a curve of this kind may end on what was found there.
fn suits(kind: SpannerKind, found: &Located) -> bool {
    matches!(
        (kind, found),
        (
            SpannerKind::Tie | SpannerKind::Glissando { .. },
            Located::Note { .. } | Located::GraceNote { .. }
        ) | (SpannerKind::Slur, Located::Chord(_))
            | (SpannerKind::OctaveLine { .. }, Located::Chord(_))
            | (SpannerKind::TrillLine, Located::Chord(_))
    )
}

/// Where in the saved document something sits, as a JSON Pointer.
///
/// The path through the score is the path through the file, because nothing
/// renames or reshapes on the way out. An `Event` is externally tagged, so its
/// variant name stands between the event and its contents.
pub fn pointer(at: &Located) -> String {
    let event = |at: &EventAt, kind: &str| {
        format!(
            "/score/parts/{}/staves/{}/measures/{}/voices/{}/events/{}/{kind}",
            at.part, at.staff, at.measure, at.voice, at.event
        )
    };
    match at {
        Located::Info => "/score/info".to_string(),
        Located::Part { part } => format!("/score/parts/{part}"),
        Located::Staff { part, staff } => format!("/score/parts/{part}/staves/{staff}"),
        Located::Group { group } => format!("/score/groups/{group}"),
        Located::Spanner { part, spanner } => format!("/score/parts/{part}/spanners/{spanner}"),
        Located::Measure {
            part,
            staff,
            measure,
        } => format!("/score/parts/{part}/staves/{staff}/measures/{measure}"),
        Located::Chord(at) => event(at, "Chord"),
        Located::Rest(at) => event(at, "Rest"),
        Located::Note { event: at, note } => format!("{}/notes/{note}", event(at, "Chord")),
        Located::Grace { event: at, grace } => format!("{}/graces/{grace}", event(at, "Chord")),
        Located::GraceNote {
            event: at,
            grace,
            note,
        } => format!("{}/graces/{grace}/notes/{note}", event(at, "Chord")),
    }
}

/// Every id in the score, with the place it was found and whether the thing
/// there is a chord holding no notes.
///
/// The model's own walk answers ids alone, and this needs the place too — for a
/// repeated id, where each of the two sits, which `Score::locate` cannot say
/// because it stops at the first.
fn places(score: &Score) -> Vec<(Id, Located, bool)> {
    let mut places = Vec::new();
    places.push((score.info.id, Located::Info, false));
    for (part, held) in score.parts.iter().enumerate() {
        places.push((held.id, Located::Part { part }, false));
        for (spanner, held) in held.spanners.iter().enumerate() {
            places.push((held.id, Located::Spanner { part, spanner }, false));
        }
        for (staff, held) in held.staves.iter().enumerate() {
            places.push((held.id, Located::Staff { part, staff }, false));
            for (measure, held) in held.measures.iter().enumerate() {
                places.push((
                    held.id,
                    Located::Measure {
                        part,
                        staff,
                        measure,
                    },
                    false,
                ));
                for (voice, held) in held.voices.iter().enumerate() {
                    for (event, held) in held.events.iter().enumerate() {
                        let at = EventAt {
                            part,
                            staff,
                            measure,
                            voice,
                            event,
                        };
                        match held {
                            Event::Rest(rest) => places.push((rest.id, Located::Rest(at), false)),
                            Event::Chord(chord) => {
                                places.push((chord.id, Located::Chord(at), chord.notes.is_empty()));
                                for (note, held) in chord.notes.iter().enumerate() {
                                    places.push((
                                        held.id,
                                        Located::Note { event: at, note },
                                        false,
                                    ));
                                }
                                for (grace, held) in chord.graces.iter().enumerate() {
                                    places.push((
                                        held.id,
                                        Located::Grace { event: at, grace },
                                        false,
                                    ));
                                    for (note, held) in held.notes.iter().enumerate() {
                                        places.push((
                                            held.id,
                                            Located::GraceNote {
                                                event: at,
                                                grace,
                                                note,
                                            },
                                            false,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    places.extend(
        score
            .groups
            .iter()
            .enumerate()
            .map(|(group, held)| (held.id, Located::Group { group }, false)),
    );
    places
}
