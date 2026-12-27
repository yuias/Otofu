//! Turning timed notes into a written score.
//!
//! A performance — or anything else with an onset and a length, such as a
//! MIDI import already in whole notes — names *when* something sounds. A
//! score names durations a reader can take in at a glance: rests, ties across
//! a beat a note may not cross unsplit, and tuplets. Quantising is the pass
//! between the two, and it happens in two stages kept in separate modules:
//! [`write`] lays already-timed spans onto a page, and [`quantise`] first
//! snaps a performance onto a grid and hands the result to it.
//!
//! `T` throughout is whatever a caller's note actually is — a pitch, a MIDI
//! import's own note id — and is carried through untouched; nothing here
//! looks inside it.

pub mod metre;
pub mod settings;
mod snap;
mod write;

pub use metre::MetreMap;
pub use settings::{GraceNotes, Rhythm, Settings};
pub use snap::{quantise, quantise_voiced};
pub use write::{tied_values, write};

use std::fmt;

use otofu_model::{Beats, Duration, TimeSignature};

/// One performed note or chord: when it sounded, for how long, and what it
/// was. The input to stage 2, [`quantise`], which snaps this onto a grid
/// before handing spans to [`write`].
#[derive(Debug, Clone, PartialEq)]
pub struct Performed<T> {
    /// When the note started sounding, in whole notes from the start of the
    /// piece.
    pub onset: Beats,
    /// How long the note sounded, in whole notes.
    pub length: Beats,
    /// Whatever the caller's note actually is; carried through untouched.
    pub payload: T,
}

/// One note or chord already placed at an exact position, ready to be written.
///
/// `end` rather than a length, because a span that has just been split at a
/// barline is naturally described by where it stops, and a length would have
/// to be added back to `onset` at every use to get there.
///
/// [`write`] requires its `Vec<Span<T>>` sorted by `onset`, each span's `end`
/// strictly after its own `onset` and no later than the next span's `onset`,
/// and `notes` never empty. A chord belongs in one span's `notes`; two spans
/// sharing an onset is a violation, not a chord. See [`QuantiseError`] for
/// what each violation returns.
#[derive(Debug, Clone, PartialEq)]
pub struct Span<T> {
    /// Where the span starts, in whole notes from the start of the piece.
    pub onset: Beats,
    /// Where the span ends, in whole notes from the start of the piece;
    /// strictly after `onset`.
    pub end: Beats,
    /// At least one note; more than one is a chord. Kept in the order given,
    /// since that order is also each note's slot for [`NoteAt`].
    pub notes: Vec<T>,
}

/// One note within one written event, addressed by where it sits.
///
/// A tie names two of these rather than two ids, because writing happens
/// before anything has an id to be named by: a caller mints ids and pushes a
/// [`otofu_model::Spanner`] afterwards, once it has walked
/// [`Quantised::measures`] and knows which note landed where.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NoteAt {
    pub measure: usize,
    pub event: usize,
    /// Index into the event's `notes`, which is also the chord's original
    /// note order — see [`Span::notes`].
    pub note: usize,
}

/// One written rest or chord.
///
/// A rest rather than a variant of its own: an empty `notes` already means
/// silence, and a rest and a chord differ in nothing else a stage-1 writer
/// decides — they take a duration and, later, a place in a tuplet exactly
/// alike.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenEvent<T> {
    pub duration: Duration,
    /// Empty for a rest.
    pub notes: Vec<T>,
    /// Grace notes crushed in before this event, in performed order; one
    /// grace per entry. Always empty for a rest.
    pub graces: Vec<T>,
    pub tuplet_start: bool,
    pub tuplet_stop: bool,
}

/// One measure's worth of written events.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenMeasure<T> {
    pub time: TimeSignature,
    pub events: Vec<WrittenEvent<T>>,
}

/// A written score fragment for one voice, and the ties running through it.
///
/// Ties are held apart from the measures rather than as a flag on an event,
/// for the same reason [`otofu_model::Spanner`] is held on the part rather
/// than on a chord: a curve names two ends, and an event does not know what
/// it is tied to just by knowing it is tied.
#[derive(Debug, Clone, PartialEq)]
pub struct Quantised<T> {
    pub measures: Vec<WrittenMeasure<T>>,
    pub ties: Vec<(NoteAt, NoteAt)>,
}

/// Why a set of spans could not be written.
///
/// `#[non_exhaustive]`: a future validation rule may add a variant, and a
/// caller matching on this today should not have to be revisited every time
/// one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum QuantiseError {
    /// A span falls in a measure under *senza misura*, which has no grid to
    /// write it onto.
    FreeMetre,
    /// A span starts before the piece does.
    NegativeOnset,
    /// An endpoint is not on the grid stage 1 accepts: within a beat, its
    /// offset from the bar start must have a denominator of 2^k no finer
    /// than 256 (the shortest written value), or of 3·2^k no finer than 384
    /// where that beat is a triplet beat in a metre plain enough to write
    /// one (not compound, not additive) — anything else, such as a fifth or
    /// a seventh, or anything finer than this step could ever notate, is
    /// refused.
    OffGrid { at: Beats },
    /// A span's `end` is not strictly after its `onset`.
    EmptySpan,
    /// A span has no notes — see [`Span::notes`].
    EmptyNotes,
    /// The spans given to [`write`] were not sorted by `onset`, a
    /// precondition it relies on rather than enforces by sorting them itself.
    SpansNotSorted,
    /// Two spans overlap: an earlier span's `end` falls after a later span's
    /// `onset`. A chord belongs in one [`Span`]'s `notes`, not two spans
    /// sharing an onset.
    OverlappingSpans,
    /// A metre with no beats, or a zero beat type, has no measure length to
    /// lay a grid onto.
    ZeroLengthMetre,
}

impl fmt::Display for QuantiseError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FreeMetre => write!(out, "a span falls under senza misura, which has no grid"),
            Self::NegativeOnset => write!(out, "a span starts before the piece does"),
            Self::OffGrid { at } => write!(out, "{at} is not on the grid this step accepts"),
            Self::EmptySpan => write!(out, "a span's end is not strictly after its onset"),
            Self::EmptyNotes => write!(out, "a span has no notes"),
            Self::SpansNotSorted => write!(out, "spans must be sorted by onset"),
            Self::OverlappingSpans => write!(out, "a span overlaps the span before it"),
            Self::ZeroLengthMetre => write!(out, "a metre with no beats has no measure length"),
        }
    }
}

impl std::error::Error for QuantiseError {}
