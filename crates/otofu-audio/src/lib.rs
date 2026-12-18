//! Plays a performance through the nod audio engine.

#[doc(hidden)]
pub mod manual;
mod player;
mod sequence;

pub use player::{Instruments, Loaded, Output, PlayError, Player, Start, State};
pub use sequence::{PARTS_PER_UNIT, sequence};
