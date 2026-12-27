//! What the command line says about a score in words: the score itself in the
//! text form, findings, the names of places in it, and the checks of its music.

// A finding is the error of this crate, and it is made once for a mistake a
// person has to read, so its size costs nothing that boxing would save.
#![allow(clippy::result_large_err)]

pub mod check;
pub mod finding;
pub mod form;
pub mod place;
pub mod show;

pub use check::check;
pub use finding::{Finding, Severity};
pub use show::show;
