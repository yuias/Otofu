//! What a file could get wrong, and what is done about it.
//!
//! A score built by the importer or by an edit is correct by construction. One
//! read from a file is not: it may have been hand-edited, written by an older
//! build, or truncated. This is the boundary where that is caught, rather than
//! the engraver, which would meet the damage as a curve drawn to nowhere.

use std::collections::HashSet;

use otofu_model::{Id, Located, Score, SpannerKind};

/// Why a document could not be read.
#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("the document is not valid JSON: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("the document is version {found}; this build reads version {understood}")]
    Version { found: u32, understood: u32 },
    #[error("id {0:?} names more than one thing")]
    RepeatedId(Id),
    #[error("something in the document was never given an id")]
    Unassigned,
    #[error("a spanner ends on id {0:?}, which names nothing")]
    DanglingEnd(Id),
    #[error("a {kind:?} may not end on {found:?}")]
    WrongEnd { kind: SpannerKind, found: Located },
}

/// Checks everything a well-formed score promises and a file might not keep.
pub(crate) fn score(score: &Score) -> Result<(), DocumentError> {
    let mut seen = HashSet::new();
    for id in score.ids() {
        if !id.is_assigned() {
            return Err(DocumentError::Unassigned);
        }
        if !seen.insert(id) {
            return Err(DocumentError::RepeatedId(id));
        }
    }

    for part in &score.parts {
        for spanner in &part.spanners {
            for end in [spanner.from, spanner.to] {
                let found = score.locate(end).ok_or(DocumentError::DanglingEnd(end))?;
                let fits = match (spanner.kind, found) {
                    // A tie holds one note on into the next; a slur draws a
                    // phrase over a run of chords.
                    (SpannerKind::Tie, Located::Note { .. } | Located::GraceNote { .. })
                    | (SpannerKind::Slur, Located::Chord(_)) => true,
                    _ => false,
                };
                if !fits {
                    return Err(DocumentError::WrongEnd {
                        kind: spanner.kind,
                        found,
                    });
                }
            }
        }
    }
    Ok(())
}
