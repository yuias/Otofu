//! What the command line says about a score in words: the score itself in the
//! text form, both ways, findings, the names of places in it, and the checks of
//! its music.

// A finding is the error of this crate, and it is made once for a mistake a
// person has to read, so its size costs nothing that boxing would save.
#![allow(clippy::result_large_err)]

pub mod build;
pub mod check;
pub mod drums;
pub mod edit;
pub mod finding;
pub mod form;
pub mod place;
mod range;
pub mod show;

pub use build::{build, from_text};
pub use check::check;
pub use edit::{Outcome, edit, edit_text};
pub use finding::{Finding, Severity};
pub use show::show;
