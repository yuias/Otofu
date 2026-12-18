//! What a score sounds like, without any audio.
//!
//! The crate depends on the model only, so a front end of any kind can use it.

mod order;
mod sounds;

use otofu_model::Beats;

pub use order::{bar_lengths, played_order};
pub use sounds::{PartSound, drum_key, part_sound};

/// A point in time, counted in ticks of the written (not the heard) tempo.
pub type Tick = u64;

/// Ticks per quarter note.
pub const PPQ: u64 = 3840;

/// A moment of the written score.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub measure: usize,
    /// Whole notes from the start of the measure.
    pub onset: Beats,
}

/// One measure as played; a repeat gives the same measure more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayedBar {
    pub measure: usize,
    pub start: Tick,
    pub length: Tick,
}
