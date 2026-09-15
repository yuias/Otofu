//! What a user has asked the quantiser to do.

use otofu_model::{Beats, NoteValue};
use serde::{Deserialize, Serialize};

/// Whether tuplets are written at all, and if so how freely.
///
/// Read by stage 2 when it chooses a beat's grid. Stage 1 writes a triplet
/// beat whenever its input spans already sit on one, whatever this says —
/// the plan's "on grid" rule for stage 1 does not mention it, and a caller
/// that bypasses stage 2 (a MIDI import, say) has no other way to ask for
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Rhythm {
    /// Every onset snaps to the dyadic grid; no triplet is ever chosen.
    NoTuplets,
    /// A beat may be read as a triplet when that fits the performance better.
    #[default]
    MixRhythms,
}

/// Everything a user can tune about how a performance is written down.
///
/// Every default here is a proposal rather than a value taken from Finale,
/// which is unverified; see `.claude/quantise.md` for what was checked and
/// what was not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The finest value stage 2 will snap an onset to.
    pub smallest_note_value: NoteValue,
    pub rhythm: Rhythm,
    /// A performed note shorter than this, in whole notes, is dropped before
    /// snapping rather than being rounded up to something audible it never
    /// was. In whole notes rather than Finale's EDUs, so a UI converts.
    pub remove_notes_smaller_than: Beats,
    /// Extend a rest into the gap that follows it, where the split rules
    /// would allow, rather than writing the gap as rests of its own.
    pub minimize_number_of_rests: bool,
    /// Let a note starting half a beat before an even-numbered beat cross it
    /// instead of being split and tied there (N4 in
    /// `.claude/quantise-plan.md`). Never applies in a compound or additive
    /// metre.
    pub soften_syncopations: bool,
    pub allow_dotted_rests_in_simple_meters: bool,
    pub allow_dotted_rests_in_compound_meters: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            smallest_note_value: NoteValue::Sixteenth,
            rhythm: Rhythm::MixRhythms,
            remove_notes_smaller_than: Beats::new(1, 64),
            minimize_number_of_rests: true,
            soften_syncopations: false,
            allow_dotted_rests_in_simple_meters: false,
            allow_dotted_rests_in_compound_meters: true,
        }
    }
}
