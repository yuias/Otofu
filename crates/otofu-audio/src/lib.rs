//! Plays a performance through the nod audio engine.

#[cfg(target_os = "macos")]
mod dls;
#[doc(hidden)]
pub mod manual;
mod player;
mod sequence;

pub use player::{Instruments, Level, Loaded, Output, PlayError, Player, Start, State};
pub use sequence::{PARTS_PER_UNIT, sequence};

#[cfg(target_os = "macos")]
pub use dls::system;
