//! What a user has asked the quantiser to do.

use otofu_model::{Beats, NoteValue};
use serde::{Deserialize, Serialize};

/// Whether tuplets are written at all, and if so how freely.
///
/// Read by stage 2 when it chooses a beat's grid. Stage 1 writes a triplet
/// beat whenever its input spans already sit on one, whatever this says —
/// stage 1's own "on grid" rule does not mention it, and a caller that
/// bypasses stage 2 (a MIDI import, say) has no other way to ask for one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Rhythm {
    /// Every onset snaps to the dyadic grid; no triplet is ever chosen.
    NoTuplets,
    /// A beat may be read as a triplet when that fits the performance better.
    #[default]
    MixRhythms,
    /// Finale's third radio button: a beat's onsets are spread evenly over it.
    SpaceNotesEvenlyInBeat,
}

/// Finale's Allow / Remove / Convert to Real Notes radio group, governing a
/// note performed shorter than [`Settings::smallest_note_value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GraceNotes {
    /// Such a note is written as a grace attached to the note after it.
    Allow,
    /// Such a note is dropped.
    Remove,
    /// Such a note is lengthened to `smallest_note_value` and then snapped
    /// like any other. The default, because it writes what snapping alone
    /// would — a short note widened to one grid step — wherever the grid step
    /// equals `smallest_note_value`; only a beat whose grid is finer, as in
    /// an x/32 metre, now gets the longer value.
    #[default]
    ConvertToRealNotes,
}

/// Everything a user can tune about how a performance is written down.
///
/// Every default here is a proposal rather than a value taken from Finale;
/// none has been checked against the real application yet.
///
/// `#[serde(default)]`: a settings file saved before a field existed should
/// still load, the missing field falling back to its default rather than
/// refusing the whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The finest value stage 2 will snap an onset to.
    pub smallest_note_value: NoteValue,
    pub rhythm: Rhythm,
    /// A performed note shorter than this, in whole notes, is dropped before
    /// snapping rather than being rounded up to something audible it never
    /// was. In whole notes rather than Finale's EDUs, so a UI converts.
    pub remove_notes_smaller_than: Beats,
    /// Close a short gap after a note by extending that note into it, where
    /// the split rules allow, rather than writing the gap as rests of its
    /// own.
    pub minimize_number_of_rests: bool,
    /// Let a note starting half a beat before an even-numbered beat cross it
    /// instead of being split and tied there (N4). Never applies in a
    /// compound or additive metre.
    pub soften_syncopations: bool,
    /// Whether a dotted rest may stand for an adjacent (v, v/2) pair in a
    /// simple ungrouped metre. An additive metre (such as `3+2/8`) is not
    /// simple or compound but is governed by this setting too, since it has
    /// no dotted beat of its own for `allow_dotted_rests_in_compound_meters`
    /// to mean anything about.
    pub allow_dotted_rests_in_simple_meters: bool,
    pub allow_dotted_rests_in_compound_meters: bool,
    /// Write overlapping notes that share no onset in a second voice rather
    /// than cutting them at the next onset. Only `quantise_voiced` honours
    /// it; `quantise` has no pitch order to orient two voices by.
    pub include_voice_two: bool,
    pub grace_notes: GraceNotes,
    /// The finest value a note *end* snaps to; onsets keep
    /// `smallest_note_value`. (UNVERIFIED reading of Finale's setting.)
    pub sensitivity_level: NoteValue,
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
            include_voice_two: false,
            grace_notes: GraceNotes::default(),
            sensitivity_level: NoteValue::Sixteenth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_file_saved_before_a_field_existed_still_loads() {
        // No `allow_dotted_rests_in_compound_meters` key — as a file saved
        // before that field was added would look.
        let json = r#"{
            "smallest_note_value": "Sixteenth",
            "rhythm": "MixRhythms",
            "remove_notes_smaller_than": [1, 64],
            "minimize_number_of_rests": true,
            "soften_syncopations": false,
            "allow_dotted_rests_in_simple_meters": false
        }"#;
        let settings: Settings =
            serde_json::from_str(json).expect("a missing field should fall back to its default");
        assert_eq!(
            settings.allow_dotted_rests_in_compound_meters,
            Settings::default().allow_dotted_rests_in_compound_meters
        );
        assert_eq!(
            settings.include_voice_two,
            Settings::default().include_voice_two
        );
        assert_eq!(settings.grace_notes, Settings::default().grace_notes);
        assert_eq!(
            settings.sensitivity_level,
            Settings::default().sensitivity_level
        );
    }
}
