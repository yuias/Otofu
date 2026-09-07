//! The score tree: parts, measures, voices and the events inside them.

use crate::duration::{Beats, Duration, NoteValue};
use crate::pitch::{Accidental, Pitch};

/// A clef shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClefShape {
    G,
    F,
    C,
    Percussion,
}

impl ClefShape {
    /// The diatonic step the clef names, counted from C0 upwards, when the
    /// clef sits on its own reference line.
    ///
    /// A G clef names G4, an F clef F3 and a C clef C4.
    const fn reference_position(self) -> i32 {
        match self {
            // G4
            Self::G => 4 * 7 + 4,
            // F3
            Self::F => 3 * 7 + 3,
            // C4, also used as a neutral reference for percussion.
            Self::C | Self::Percussion => 4 * 7,
        }
    }

    pub const fn glyph_name(self) -> &'static str {
        match self {
            Self::G => "gClef",
            Self::F => "fClef",
            Self::C => "cClef",
            Self::Percussion => "unpitchedPercussionClef1",
        }
    }
}

/// A clef placed on a specific staff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Clef {
    pub shape: ClefShape,
    /// Which staff line the clef sits on, counting the bottom line as 1.
    pub line: u8,
    /// Transposition in octaves shown by a small 8 or 15, e.g. -1 for a tenor
    /// G clef.
    pub octave_change: i8,
}

impl Clef {
    pub const TREBLE: Self = Self {
        shape: ClefShape::G,
        line: 2,
        octave_change: 0,
    };
    pub const BASS: Self = Self {
        shape: ClefShape::F,
        line: 4,
        octave_change: 0,
    };
    pub const ALTO: Self = Self {
        shape: ClefShape::C,
        line: 3,
        octave_change: 0,
    };

    /// The diatonic position sitting on the staff's bottom line.
    ///
    /// Vertical placement of every notehead is derived from this, so it is the
    /// single point where clef semantics enter the layout.
    pub fn bottom_line_position(&self) -> i32 {
        // The clef's reference pitch sits on `line`; each line is two diatonic
        // steps, and an octave shift moves everything by seven.
        self.shape.reference_position() - 2 * (self.line as i32 - 1) + 7 * self.octave_change as i32
    }
}

/// A key signature, expressed as a position on the circle of fifths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Key {
    /// Positive counts sharps, negative counts flats.
    pub fifths: i8,
}

impl Key {
    pub const C_MAJOR: Self = Self { fifths: 0 };
}

/// How a time signature is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimeSymbol {
    #[default]
    Numeric,
    /// The C of common time.
    Common,
    /// The struck C of cut time.
    Cut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    pub beats: u8,
    pub beat_type: u8,
    pub symbol: TimeSymbol,
}

impl TimeSignature {
    pub const fn new(beats: u8, beat_type: u8) -> Self {
        Self {
            beats,
            beat_type,
            symbol: TimeSymbol::Numeric,
        }
    }

    /// The length of one full measure in this metre.
    pub fn measure_length(&self) -> Beats {
        Beats::new(self.beats as i64, self.beat_type.max(1) as i64)
    }
}

/// The barline drawn at one edge of a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Barline {
    #[default]
    Regular,
    Double,
    Final,
    None,
    /// The dotted barline opening a repeated section. Only ever at a measure's
    /// left edge.
    RepeatStart,
    /// The one closing it, at a measure's right edge.
    RepeatEnd,
}

/// How a first- or second-time bracket over a repeated section ends.
///
/// The source marks an ending's two ends rather than its span, as it does for a
/// slur: it opens on one measure and closes on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndingStop {
    /// Turned down at its right end, closing the bar off.
    Hooked,
    /// Left open, which is what a last time asks for.
    Open,
}

/// Which way a stem points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum StemDirection {
    /// Chosen by the engraver from the notes' staff positions.
    #[default]
    Automatic,
    Up,
    Down,
    /// Explicitly stemless, as MusicXML's `<stem>none</stem>`.
    None,
}

/// A mark on a single note saying how it is to be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Articulation {
    Staccato,
    Staccatissimo,
    Accent,
    /// The vertical wedge, written `strong-accent` in MusicXML.
    Marcato,
    Tenuto,
}

impl Articulation {
    /// The SMuFL glyph for this mark on the given side of the note.
    pub const fn glyph_name(self, above: bool) -> &'static str {
        match (self, above) {
            (Self::Staccato, true) => "articStaccatoAbove",
            (Self::Staccato, false) => "articStaccatoBelow",
            (Self::Staccatissimo, true) => "articStaccatissimoAbove",
            (Self::Staccatissimo, false) => "articStaccatissimoBelow",
            (Self::Accent, true) => "articAccentAbove",
            (Self::Accent, false) => "articAccentBelow",
            (Self::Marcato, true) => "articMarcatoAbove",
            (Self::Marcato, false) => "articMarcatoBelow",
            (Self::Tenuto, true) => "articTenutoAbove",
            (Self::Tenuto, false) => "articTenutoBelow",
        }
    }
}

/// Which side of the notes a curve or a mark is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Placement {
    Above,
    Below,
}

/// Which end of a slur a chord carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlurEnd {
    Start,
    Stop,
}

/// One end of a slur, attached to the chord it begins or ends on.
///
/// A slur is a span, but it is stored at its ends rather than as a separate
/// object: the ends are what an edit moves, and a span held elsewhere would
/// have to be repaired every time a note is inserted between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slur {
    /// The source's own number, which is what tells overlapping or nested
    /// slurs apart. Sources that never overlap them write 1 throughout.
    pub number: u8,
    pub end: SlurEnd,
    /// Set only when the source asked for a side; otherwise the engraver picks
    /// the side away from the stems.
    pub placement: Option<Placement>,
}

/// Which way a hairpin opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hairpin {
    /// Opening rightwards: get louder.
    Crescendo,
    /// Closing rightwards: get softer.
    Diminuendo,
}

/// Something written against the music rather than sounded.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DirectionKind {
    /// A dynamic mark, held as it is printed rather than as a level, because
    /// `sfz` and `fp` are not points on a scale.
    Dynamic(String),
    /// Free text: a tempo, a word of instruction, a character marking.
    /// An instruction written out, such as `Andante` or `dolce`. How it is
    /// set carries meaning here: a tempo is upright and a manner of playing
    /// italic, so the source's choice is kept rather than guessed at.
    Words {
        text: String,
        italic: bool,
        bold: bool,
    },
    /// Where a hairpin opens. The `number` tells overlapping hairpins apart,
    /// as a slur's does; sources that never overlap them write 1 throughout.
    HairpinStart { number: u8, shape: Hairpin },
    /// Where the hairpin of that number closes. Which way it opened is only
    /// recorded at its start, which is where the source puts it too.
    HairpinStop { number: u8 },
    /// The sustaining pedal going down. `line` asks for the bracket that runs
    /// under the passage rather than the word Ped., which is the source's
    /// choice and not the engraver's: the two say the same thing but a reader
    /// follows them differently.
    PedalDown { line: bool },
    /// The pedal coming up.
    PedalUp,
    /// The pedal released and taken again without a break in the sound.
    PedalChange,
}

/// A direction and the side of the staff it belongs on.
///
/// Directions hang off the event they precede rather than off a position in
/// the measure. A dynamic belongs to the note it marks, and stays with it when
/// the music around it is edited; a time it merely sat at would have to be
/// renumbered by every insertion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Direction {
    pub kind: DirectionKind,
    /// Set only when the source asked for a side; otherwise dynamics go below
    /// the staff and words above it.
    pub placement: Option<Placement>,
}

/// A single written note, always part of a [`Chord`].
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub pitch: Pitch,
    /// The accidental to draw, if any. Independent of [`Pitch::alter`], which
    /// says what the note sounds like rather than what is printed.
    pub accidental: Option<Accidental>,
    /// Whether a tie starts or stops here.
    pub tie_start: bool,
    pub tie_stop: bool,
}

impl Note {
    pub fn new(pitch: Pitch) -> Self {
        Self {
            pitch,
            accidental: None,
            tie_start: false,
            tie_stop: false,
        }
    }
}

/// One or more noteheads sharing a stem and a duration.
#[derive(Debug, Clone, PartialEq)]
pub struct Chord {
    pub duration: Duration,
    /// At least one note; a single-element chord is an ordinary note.
    pub notes: Vec<Note>,
    pub stem: StemDirection,
    /// Beaming as the source wrote it, one entry per beam level, outermost
    /// first. Empty means the source said nothing, and the engraver groups the
    /// notes by the metre instead.
    pub beams: Vec<BeamAction>,
    /// Whether a tuplet opens or closes here. The ratio itself lives on
    /// [`Duration`], which is what the timing needs; these only say where the
    /// bracket and its number belong.
    pub tuplet_start: bool,
    pub tuplet_stop: bool,
    /// Slur ends beginning or finishing on this chord.
    pub slurs: Vec<Slur>,
    /// Marks written against the chord, outermost last.
    pub articulations: Vec<Articulation>,
    /// Directions printed at this chord.
    pub directions: Vec<Direction>,
    /// Syllables sung on this chord, one per verse.
    pub lyrics: Vec<Lyric>,
    /// Ornaments crushed in before this chord, in the order they are played.
    pub graces: Vec<Grace>,
}

/// Where a syllable falls in the word it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Syllabic {
    /// A word of one syllable.
    #[default]
    Single,
    Begin,
    Middle,
    End,
}

/// One syllable sung on one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lyric {
    /// Which verse it belongs to, counted from one.
    pub number: u8,
    pub text: String,
    pub syllabic: Syllabic,
    /// Whether the syllable is held on over the notes that follow, which is
    /// drawn as a line running out from it.
    pub extend: bool,
}

impl Chord {
    pub fn single(pitch: Pitch, duration: Duration) -> Self {
        Self {
            duration,
            notes: vec![Note::new(pitch)],
            stem: StemDirection::Automatic,
            beams: Vec::new(),
            tuplet_start: false,
            tuplet_stop: false,
            slurs: Vec::new(),
            articulations: Vec::new(),
            directions: Vec::new(),
            lyrics: Vec::new(),
            graces: Vec::new(),
        }
    }
}

/// What one beam level does at one chord.
///
/// A note carries one of these per beam level, so a sixteenth inside an eighth
/// group is `[Continue, ForwardHook]`. The vocabulary is the one interchange
/// formats use, because it is the only lossless way to record a beaming that a
/// human chose rather than one a rule produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BeamAction {
    Begin,
    Continue,
    End,
    /// A stub pointing right, for a short note that starts a subdivision.
    ForwardHook,
    /// A stub pointing left.
    BackwardHook,
}

/// A silence.
#[derive(Debug, Clone, PartialEq)]
pub struct Rest {
    pub duration: Duration,
    /// A rest that fills the whole measure regardless of the metre, drawn
    /// centred as a whole rest.
    pub full_measure: bool,
    /// Whether the rest is printed. An unprinted rest still occupies its time,
    /// which is how a voice that starts partway through a measure — or one
    /// whose source hid a rest outright — keeps its later notes in place.
    pub visible: bool,
    /// See [`Chord::tuplet_start`].
    pub tuplet_start: bool,
    pub tuplet_stop: bool,
    /// Directions printed at this rest.
    pub directions: Vec<Direction>,
}

impl Rest {
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            full_measure: false,
            visible: true,
            tuplet_start: false,
            tuplet_stop: false,
            directions: Vec::new(),
        }
    }

    /// A rest that holds its place without being printed.
    pub fn spacer(duration: Duration) -> Self {
        Self {
            visible: false,
            ..Self::new(duration)
        }
    }
}

/// Something occupying musical time in a voice.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Chord(Chord),
    Rest(Rest),
}

impl Event {
    pub fn duration(&self) -> Duration {
        match self {
            Self::Chord(chord) => chord.duration,
            Self::Rest(rest) => rest.duration,
        }
    }

    pub fn whole_notes(&self) -> Beats {
        self.duration().whole_notes()
    }
}

/// A monophonic stream of events within a measure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Voice {
    /// Voice number as written in the source, used to keep stem directions and
    /// vertical offsets stable across measures.
    pub number: u8,
    /// Events in performance order; the model does not store absolute onsets
    /// because every edit would have to renumber them.
    pub events: Vec<Event>,
}

impl Voice {
    pub fn new(number: u8) -> Self {
        Self {
            number,
            events: Vec::new(),
        }
    }

    /// Total written length of the voice.
    pub fn length(&self) -> Beats {
        self.events.iter().map(Event::whole_notes).sum()
    }
}

/// Attributes that take effect at the start of a measure.
///
/// Each is `None` when the measure inherits the previous one's value, which is
/// also what decides whether the engraver reprints the symbol.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeasureAttributes {
    pub clef: Option<Clef>,
    pub key: Option<Key>,
    pub time: Option<TimeSignature>,
}

/// One measure of one staff.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measure {
    /// The number printed above the measure; not necessarily its index.
    pub number: u32,
    pub attributes: MeasureAttributes,
    pub voices: Vec<Voice>,
    /// Drawn at the measure's left edge. Only a repeat opening asks for one;
    /// every other measure simply abuts the one before it.
    pub left_barline: Option<Barline>,
    pub right_barline: Barline,
    /// Numbers of the endings opening above this measure, in the order the
    /// source gives them: `1, 2` for a bar taken both the first and second
    /// time.
    pub ending_start: Option<Vec<u8>>,
    /// How an ending closing above this measure ends.
    pub ending_stop: Option<EndingStop>,
    /// How many measures of rest this one stands for, where the source says so
    /// rather than writing them out.
    ///
    /// Declared on the first measure of the run. An exporter that states this
    /// often leaves the measures it covers empty rather than filling them with
    /// rests, which is why it has to be read: an empty measure is not silence,
    /// it is nothing, and nothing is not something to gather.
    pub multiple_rest: Option<u32>,
    /// How many times a section closing here is played, where the source says.
    ///
    /// A repeat is played twice unless told otherwise, so this is written down
    /// only where a source states it — and it is stated as the source states
    /// it, including the twice that needs no printing.
    pub repeat_times: Option<u8>,
}

impl Measure {
    pub fn new(number: u32) -> Self {
        Self {
            number,
            ..Self::default()
        }
    }

    /// The longest voice, which is what the measure's width must accommodate.
    pub fn length(&self) -> Beats {
        self.voices
            .iter()
            .map(Voice::length)
            .max()
            .unwrap_or_default()
    }
}

/// A staff belonging to a part, holding that part's measures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Staff {
    pub measures: Vec<Measure>,
}

/// Ornamental notes crushed in before the chord they belong to.
///
/// Held on that chord rather than standing in the voice as events of their own,
/// because a grace note has no written length: it takes its time from the note
/// it ornaments, and a voice whose events are addressed by duration has nowhere
/// to put one.
///
/// The small slur running from the graces to their principal is not recorded.
/// It is part of the notation rather than a mark a source chooses, and sources
/// disagree about whether to write it, so it is drawn either way — which also
/// keeps a slur that a source did write from being left with no event to hang
/// on once its grace is folded in here.
#[derive(Debug, Clone, PartialEq)]
pub struct Grace {
    pub notes: Vec<Note>,
    /// Decides the flag or the beam. Not a [`Duration`]: a grace note takes no
    /// dots, joins no tuplet, and occupies no time to be asked for.
    pub value: NoteValue,
    /// The stroke through the stem of an acciaccatura.
    pub slash: bool,
}

impl Grace {
    pub fn single(pitch: Pitch, value: NoteValue) -> Self {
        Self {
            notes: vec![Note::new(pitch)],
            value,
            slash: false,
        }
    }
}

/// One instrument or performer's music.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    /// Identifier from the source file, kept so that later passes can refer
    /// back to it.
    pub id: String,
    pub name: Option<String>,
    pub abbreviation: Option<String>,
    /// One entry per staff; a piano part has two.
    pub staves: Vec<Staff>,
}

impl Part {
    pub fn measure_count(&self) -> usize {
        self.staves
            .iter()
            .map(|staff| staff.measures.len())
            .max()
            .unwrap_or(0)
    }
}

/// The symbol drawn down the left of a run of staves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GroupSymbol {
    /// Grouped for the barlines and the name, but nothing is drawn.
    #[default]
    None,
    /// The square bracket a full score puts around a family of instruments.
    Bracket,
    /// The curly brace of a keyboard or a harp.
    Brace,
    /// A plain thin line, used for a group inside a bracket such as divided
    /// strings.
    Line,
}

/// A run of parts a score shows as belonging together.
///
/// Groups nest: the strings carry one bracket and the divided violins inside
/// them another, so a part may be in several at once. They are kept beside the
/// parts rather than inside them because a group is a fact about the score's
/// presentation, and the same parts may be grouped differently in a full score
/// and in a reduction.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartGroup {
    /// Index of the first part, and one past the last.
    pub first: usize,
    pub end: usize,
    pub symbol: GroupSymbol,
    pub name: Option<String>,
    pub abbreviation: Option<String>,
    /// Whether barlines run from the group's first staff to its last.
    pub barline: bool,
}

impl PartGroup {
    pub fn contains(&self, part: usize) -> bool {
        (self.first..self.end).contains(&part)
    }

    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.first)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Titling shown above the first system.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScoreInfo {
    pub title: Option<String>,
    /// A second line under the title: a movement, or what the piece is a
    /// setting of.
    pub subtitle: Option<String>,
    pub composer: Option<String>,
    pub arranger: Option<String>,
    pub lyricist: Option<String>,
    /// The rights line, which belongs at the foot of the first page rather
    /// than with the other credits.
    pub copyright: Option<String>,
}

/// A complete score.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Score {
    pub info: ScoreInfo,
    pub parts: Vec<Part>,
    /// Bracketed families, outermost first where they nest.
    pub groups: Vec<PartGroup>,
}

impl Score {
    pub fn new() -> Self {
        Self::default()
    }

    /// The largest measure count across parts, which is how many measures the
    /// score as a whole has.
    pub fn measure_count(&self) -> usize {
        self.parts
            .iter()
            .map(Part::measure_count)
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::Step;

    #[test]
    fn treble_clef_puts_e4_on_the_bottom_line() {
        let bottom = Clef::TREBLE.bottom_line_position();
        assert_eq!(bottom, Pitch::new(Step::E, 0, 4).diatonic_position());
    }

    #[test]
    fn bass_clef_puts_g2_on_the_bottom_line() {
        let bottom = Clef::BASS.bottom_line_position();
        assert_eq!(bottom, Pitch::new(Step::G, 0, 2).diatonic_position());
    }

    #[test]
    fn alto_clef_puts_f3_on_the_bottom_line() {
        let bottom = Clef::ALTO.bottom_line_position();
        assert_eq!(bottom, Pitch::new(Step::F, 0, 3).diatonic_position());
    }
}
