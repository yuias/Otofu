//! How the drums of a percussion staff share its two voices.

use otofu_model::{Step, percussion::drum};

/// A percussion staff's voice-2 ordering: the diatonic position the drum's
/// display sits at, so a cymbal drawn high on the staff outranks a bass drum
/// drawn low and takes voice 1 (stems up), the same way a higher pitch would
/// on a pitched staff.
pub(crate) fn rank(key: u8) -> i32 {
    let (display, _) = drum(key);
    let (step, octave) = display.unwrap_or((Step::B, 4));
    octave as i32 * 7 + step.diatonic_index()
}
