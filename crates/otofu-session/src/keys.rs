//! Entry from a keyboard, which has no point on the page to aim with.

use otofu_model::Beats;

/// A place in the score to enter at, exact where a click is approximate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caret {
    pub part: usize,
    pub staff: usize,
    pub measure: usize,
    /// From the start of the measure.
    pub onset: Beats,
}
