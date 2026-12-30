//! Otofu's score data model.
//!
//! The model describes music the way it is *written*, not the way an
//! interchange format serialises it: an interchange document is a stream of
//! elements with implicit state, which is convenient to exchange and awkward to
//! edit. Everything here is instead addressed positionally and carries only
//! what a user could change.
//!
//! Layout is deliberately absent. Positions, stem lengths and line breaks are
//! computed from this model by the engraver and cached separately, so that the
//! same score can be laid out for different page sizes without being modified.
//!
//! The save format is these types as `serde` writes them, so a change to what
//! is serialised changes the save format; see `docs/document-versions.md`.

mod accidentals;
pub mod duration;
pub mod edit;
mod harmony;
pub mod instrument;
pub mod percussion;
pub mod pitch;
pub mod score;

pub use accidentals::{BarStaff, read_bar_signs, read_bar_through, tied_to, write_bar_accidentals};
pub use duration::{Beats, Duration, NoteValue, NoteheadShape, TupletRatio};
pub use edit::{Command, EditError, EventAt, Located, PartLabel, VoiceRef};
pub use instrument::{Ensemble, Family, Instrument, NameLanguage};
pub use pitch::{Accidental, Pitch, QuarterForm, Step};
pub use score::{
    Arpeggio, Articulation, BarStyle, Barline, BeamAction, Blank, Break, BreathShape, CaesuraShape,
    Chord, ChordKind, Clef, ClefShape, Degree, DegreeKind, Direction, DirectionAlign,
    DirectionKind, Enclosure, EndingStop, Event, Fermata, FermataShape, Fingering, GlissandoLine,
    Grace, GroupSymbol, Hairpin, Harmony, HarmonyNote, Id, InstrumentSwitch, Key, LineEnd, Lyric,
    LyricAlign, Measure, MeasureAttributes, Note, NotePlacement, Ornament, OrnamentKind, Part,
    PartGroup, Placement, Rest, RollDirection, Score, ScoreInfo, SlideLength, Spanner, SpannerKind,
    Staff, StemDirection, Syllabic, TREMOLO_PAIR_RATIO, TimeSignature, TimeSymbol, Transpose,
    Tremolo, TupletBracket, TupletNumber, TupletStyle, Voice, read_groups,
};
