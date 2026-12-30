//! The score tree: parts, measures, voices and the events inside them.

use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::duration::{Beats, Duration, NoteValue, NoteheadShape, TupletRatio};
use crate::instrument::Instrument;
use crate::pitch::{Accidental, Pitch, QuarterForm, Step};

/// Names one thing in a score, and goes on naming it across every edit.
///
/// Handed out by the [`Score`] and never reused within it, so an id freed by a
/// deletion is not handed to something else that an undo record may still be
/// pointing at. A position cannot do this work: inserting an event shifts every
/// index after it, and a selection, an undo record and a spanner end would all
/// come to mean something they did not.
///
/// An id takes no part in equality. Two scores that differ only in the ids they
/// happen to have handed out are the same music, and asking whether two things
/// are the same music is what every comparison in this model is for; asking
/// whether they are the same thing is what an id is for.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Id(u64);

impl Id {
    /// What something built outside a score carries until the score adopts it.
    ///
    /// Constructing a chord should not need a score to hand, so the ordinary
    /// constructors leave the id unassigned and [`Score::assign_ids`] fills in
    /// whatever is still waiting. Nothing outside the model should ever see one
    /// of these: the importer assigns before it returns, and every edit mints
    /// through the score.
    pub const UNASSIGNED: Self = Self(0);

    pub fn is_assigned(self) -> bool {
        self != Self::UNASSIGNED
    }

    /// The number this id is, for a report that has to name it.
    ///
    /// Nothing should read an id as a number to decide anything: two ids are
    /// the same thing or they are not, and their order is only the order they
    /// were handed out in.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// A clef shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
}

/// A clef placed on a specific staff line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clef {
    pub shape: ClefShape,
    /// Which staff line the clef sits on, counting the bottom line as 1.
    pub line: u8,
    /// Transposition in octaves shown by a small 8 or 15, e.g. -1 for a tenor
    /// G clef.
    #[serde(default)]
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
    /// The line MusicXML's own reader defaults a `<clef><sign>percussion`
    /// element to when it states no `<line>` of its own.
    pub const PERCUSSION: Self = Self {
        shape: ClefShape::Percussion,
        line: 3,
        octave_change: 0,
    };

    /// Whether what is read in it are drums.
    pub const fn is_percussion(self) -> bool {
        matches!(self.shape, ClefShape::Percussion)
    }

    /// The SMuFL glyph, with the small 8 or 15 that tells an octave clef from
    /// the plain one.
    pub const fn glyph_name(self) -> &'static str {
        match (self.shape, self.octave_change) {
            (ClefShape::G, -1) => "gClef8vb",
            (ClefShape::G, 1) => "gClef8va",
            (ClefShape::G, -2) => "gClef15mb",
            (ClefShape::G, 2) => "gClef15ma",
            (ClefShape::F, -1) => "fClef8vb",
            (ClefShape::F, 1) => "fClef8va",
            (ClefShape::F, -2) => "fClef15mb",
            (ClefShape::F, 2) => "fClef15ma",
            (ClefShape::C, -1) => "cClef8vb",
            (ClefShape::G, _) => "gClef",
            (ClefShape::F, _) => "fClef",
            (ClefShape::C, _) => "cClef",
            (ClefShape::Percussion, _) => "unpitchedPercussionClef1",
        }
    }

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

/// A key signature.
///
/// Almost every score carries a position on the circle of fifths, and that is
/// what cancellation and transposition are worked out from; a signature that
/// names its own accidentals is not on the circle at all and can only be laid
/// out as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    /// A position on the circle of fifths. Positive counts sharps, negative
    /// flats.
    Fifths(i8),
    /// Accidentals at chosen steps, in the order they are written.
    ///
    /// The accidental is stored rather than an alteration, because a signature
    /// is a row of drawn symbols, and an amount alone would not say which of
    /// the quarter-tone signs stands there.
    Custom(Vec<(Step, Accidental)>),
}

impl Key {
    pub const C_MAJOR: Self = Self::Fifths(0);

    /// Its place on the circle of fifths, if it has one.
    pub fn fifths(&self) -> Option<i8> {
        match self {
            Self::Fifths(fifths) => Some(*fifths),
            Self::Custom(_) => None,
        }
    }

    /// Whether the signature draws nothing at all.
    /// What this key does to a step, in quarter tones.
    ///
    /// A note written on the F line in G major sounds F sharp without anything
    /// being printed beside it, so a pitch put there has to be spelled with
    /// the signature already applied.
    pub fn alteration_quarters(&self, step: Step) -> i8 {
        match self {
            // Sharps are added in fifths upwards from F and flats downwards
            // from B, which is the order a signature is written in.
            Self::Fifths(fifths) => {
                let count = fifths.unsigned_abs().min(7) as usize;
                let written = if *fifths >= 0 {
                    &SHARP_ORDER[..count]
                } else {
                    &SHARP_ORDER[7 - count..]
                };
                if !written.contains(&step) {
                    0
                } else if *fifths >= 0 {
                    2
                } else {
                    -2
                }
            }
            Self::Custom(accidentals) => accidentals
                .iter()
                .find(|(written, _)| *written == step)
                .map_or(0, |(_, accidental)| accidental.quarters()),
        }
    }

    /// Whether two keys alter every step alike, in whatever order their signs
    /// are drawn.
    pub fn same_alterations(&self, other: &Self) -> bool {
        FLAT_ORDER
            .iter()
            .all(|&step| self.alteration_quarters(step) == other.alteration_quarters(step))
    }

    /// Whether this is the key `other`. Signatures of their own are one where
    /// they alter every step alike.
    pub fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Custom(_), Self::Custom(_)) => self.same_alterations(other),
            _ => self == other,
        }
    }

    /// The key typed as its signs, such as `Bb F#`: each a letter and a sharp
    /// or flat, in either case, with or without spaces and commas. A Japanese
    /// keyboard may leave them full-width. Signs that make up a usual key give
    /// that key, and others are drawn in the order typed. `None` where the text
    /// is no such list, or names a letter twice.
    pub fn read(text: &str) -> Option<Self> {
        let mut plain = text
            .chars()
            .map(|c| match c {
                // The full-width forms stand this far above the ASCII ones.
                '！'..='～' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
                _ => c,
            })
            .filter(|&c| !c.is_whitespace() && c != ',' && c != '、');
        let mut signs: Vec<(Step, Accidental)> = Vec::new();
        while let Some(letter) = plain.next() {
            let step = match letter.to_ascii_uppercase() {
                'C' => Step::C,
                'D' => Step::D,
                'E' => Step::E,
                'F' => Step::F,
                'G' => Step::G,
                'A' => Step::A,
                'B' => Step::B,
                _ => return None,
            };
            let sign = match plain.next()? {
                '#' | '♯' => Accidental::Sharp,
                'b' | 'B' | '♭' => Accidental::Flat,
                _ => return None,
            };
            if signs.iter().any(|&(written, _)| written == step) {
                return None;
            }
            signs.push((step, sign));
        }
        if signs.is_empty() {
            return None;
        }
        let typed = Self::Custom(signs);
        Some(typed.usual().unwrap_or(typed))
    }

    /// The key as [`Key::read`] takes it, nothing for an open one. `None` where
    /// a sign of it cannot be typed.
    pub fn signs(&self) -> Option<String> {
        let signs: Vec<(Step, i8)> = match self {
            Self::Fifths(fifths @ -7..=7) => {
                let order = if *fifths < 0 { FLAT_ORDER } else { SHARP_ORDER };
                order
                    .into_iter()
                    .map(|step| (step, self.alteration_quarters(step)))
                    .filter(|&(_, quarters)| quarters != 0)
                    .collect()
            }
            Self::Fifths(_) => return None,
            Self::Custom(signs) => signs
                .iter()
                .map(|&(step, sign)| (step, sign.quarters()))
                .collect(),
        };
        let typed: Option<Vec<String>> = signs
            .into_iter()
            .map(|(step, quarters)| match quarters {
                2 => Some(format!("{}#", step.as_str())),
                -2 => Some(format!("{}b", step.as_str())),
                _ => None,
            })
            .collect();
        Some(typed?.join(" "))
    }

    /// The key on the circle of fifths that alters every step as this one
    /// does.
    fn usual(&self) -> Option<Self> {
        (-7..=7)
            .map(Self::Fifths)
            .find(|usual| usual.same_alterations(self))
    }

    pub fn is_open(&self) -> bool {
        match self {
            Self::Fifths(fifths) => *fifths == 0,
            Self::Custom(accidentals) => accidentals.is_empty(),
        }
    }
}

/// The order in which the signs of a usual key are written.
const SHARP_ORDER: [Step; 7] = [
    Step::F,
    Step::C,
    Step::G,
    Step::D,
    Step::A,
    Step::E,
    Step::B,
];
const FLAT_ORDER: [Step; 7] = [
    Step::B,
    Step::E,
    Step::A,
    Step::D,
    Step::G,
    Step::C,
    Step::F,
];

impl Default for Key {
    fn default() -> Self {
        Self::C_MAJOR
    }
}

/// How a time signature is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TimeSymbol {
    #[default]
    Numeric,
    /// The C of common time.
    Common,
    /// The struck C of cut time.
    Cut,
}

impl TimeSymbol {
    /// The sign that stands for `beats` over `unit`, where there is one.
    pub fn standing_for(beats: u8, unit: u8) -> Option<Self> {
        match (beats, unit) {
            (4, 4) => Some(Self::Common),
            (2, 2) => Some(Self::Cut),
            _ => None,
        }
    }
}

/// The groups of a numerator as typed, such as `3+2` or `5`: each from 1, 64
/// beats in all. A Japanese keyboard may leave the digits and the plus sign
/// full-width. `None` where the text is not such a numerator.
pub fn read_groups(text: &str) -> Option<Vec<u8>> {
    let plain: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            // The full-width forms stand this far above the ASCII ones.
            '０'..='９' | '＋' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .collect();
    let groups: Vec<u8> = plain
        .split('+')
        .map(|group| group.parse().ok().filter(|&group| group > 0))
        .collect::<Option<_>>()?;
    let beats: usize = groups.iter().map(|&group| usize::from(group)).sum();
    (beats <= 64).then_some(groups)
}

/// A metre.
///
/// The numerator is kept as the groups it is written in, so `3+2/8` says what
/// it means rather than being flattened to a five. A metre written `6/8` stays
/// one group of six: normalising it to two threes would be the model deciding
/// what the writer meant, and someone who writes `6/8` rather than `3/8` twice
/// over meant something by it. The default beat for a compound metre lives
/// here, in [`TimeSignature::beat_length`], so every consumer — the engraver
/// beaming a bar, a quantiser splitting a tie — agrees on it; a written
/// beaming still overrules it in the engraver.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeSignature {
    Measured {
        /// One entry for an ordinary metre, one per addend for an additive one.
        groups: Vec<u8>,
        beat_type: u8,
        #[serde(default)]
        symbol: TimeSymbol,
    },
    /// No metre at all — *senza misura*. Barlines fall where the source puts
    /// them and nothing beams by the beat, because there is no beat to show.
    Free,
}

impl TimeSignature {
    pub fn new(beats: u8, beat_type: u8) -> Self {
        Self::grouped(vec![beats], beat_type)
    }

    /// A metre that states its own grouping, such as `3+2/8`.
    pub fn grouped(groups: Vec<u8>, beat_type: u8) -> Self {
        Self::Measured {
            groups,
            beat_type,
            symbol: TimeSymbol::Numeric,
        }
    }

    pub fn with_symbol(self, symbol: TimeSymbol) -> Self {
        match self {
            Self::Measured {
                groups, beat_type, ..
            } => Self::Measured {
                groups,
                beat_type,
                symbol,
            },
            Self::Free => Self::Free,
        }
    }

    /// The length of one full measure in this metre.
    ///
    /// Under *senza misura* a measure has no defined length, and one whole note
    /// is answered as the fallback it is: the only thing that asks is a bar
    /// with nothing in it, where a centred whole rest is what would be drawn
    /// either way.
    pub fn measure_length(&self) -> Beats {
        match self {
            Self::Measured { .. } => {
                Beats::new(self.beats() as i64, self.beat_type().max(1) as i64)
            }
            Self::Free => Beats::from_integer(1),
        }
    }

    /// A stretch of silence written as rests a reader can take in at a glance.
    ///
    /// `from` and the answer are measured from the start of a measure, in
    /// whole notes. A rest may not start at a position finer than its own
    /// value: a half rest belongs on the first or the third beat of four-four
    /// and nowhere else, which is why a beat of silence from the second beat
    /// is written as a quarter and then a half rather than as a dotted half.
    /// That one rule produces the conventional answer for every simple metre.
    ///
    /// In an additive metre no rest runs over the start of a group, and each
    /// group is written from its own start as a bar would be.
    ///
    /// Approximate in a compound metre, where a reader expects its dotted beats
    /// rather than the binary grid; and a length no run of values
    /// expresses — the remainder of a tuplet — is answered as one
    /// [`Duration::Exact`], which is what it is.
    pub fn rests(&self, from: Beats, length: Beats) -> Vec<Duration> {
        let measure = self.measure_length();
        if length <= Beats::from_integer(0) {
            return Vec::new();
        }
        if from == Beats::from_integer(0) && length == measure {
            return vec![Duration::Measure];
        }
        // Every written value halves the one above it, so a length or a
        // position that is not a whole number of some power-of-two fraction is
        // outside the grid entirely. Chopping at it produces an ever finer
        // run of rests that never reaches the end.
        let dyadic = |value: Beats| (*value.denom() as u64).is_power_of_two();
        if !dyadic(from) || !dyadic(length) {
            return vec![Duration::Exact(length)];
        }

        let mut written = Vec::new();
        let (mut at, end) = (from, from + length);
        while at < end {
            let (start, next) = self.group_around(at);
            let stop = next.map_or(end, |next| next.min(end));
            let fits = NoteValue::ALL.into_iter().find(|value| {
                let span = value.whole_notes();
                span <= stop - at && span <= measure && ((at - start) / span).is_integer()
            });
            match fits {
                Some(value) => {
                    written.push(Duration::new(value));
                    at += value.whole_notes();
                }
                None => {
                    written.push(Duration::Exact(end - at));
                    break;
                }
            }
        }
        written
    }

    /// Where the group of an additive metre that `at` falls in starts, and
    /// where it ends; past the last one there is no end. A metre of one group
    /// has the barline for its start and no end.
    fn group_around(&self, at: Beats) -> (Beats, Option<Beats>) {
        let mut start = Beats::default();
        if let [_, _, ..] = self.groups() {
            for &group in self.groups() {
                let end = start + Beats::new(group.into(), self.beat_type().max(1).into());
                if at < end {
                    return (start, Some(end));
                }
                start = end;
            }
        }
        (start, None)
    }

    /// The numerator, in the groups it is written as; empty where there is no
    /// metre to write.
    pub fn groups(&self) -> &[u8] {
        match self {
            Self::Measured { groups, .. } => groups,
            Self::Free => &[],
        }
    }

    /// The whole numerator, however it is grouped.
    pub fn beats(&self) -> u8 {
        self.groups().iter().copied().sum()
    }

    pub fn beat_type(&self) -> u8 {
        match self {
            Self::Measured { beat_type, .. } => *beat_type,
            Self::Free => 4,
        }
    }

    pub fn symbol(&self) -> TimeSymbol {
        match self {
            Self::Measured { symbol, .. } => *symbol,
            Self::Free => TimeSymbol::Numeric,
        }
    }

    /// Whether the metre draws a signature at all.
    pub fn is_printed(&self) -> bool {
        matches!(self, Self::Measured { .. })
    }

    /// The unit a bar divides into, where the metre does not group itself.
    ///
    /// Compound metres beat in dotted values, so 6/8 groups in threes rather
    /// than showing six separate eighths. 3/8 counts among them: its bar is
    /// one beat, and its three eighths belong together rather than standing
    /// apart. An additive metre such as `3+2/8` states its own grouping
    /// instead — see [`TimeSignature::groups`] — and a caller beaming or
    /// tying by the beat should prefer that grouping when it has more than
    /// one entry.
    ///
    /// *Senza misura* has no metre to divide, but [`TimeSignature::beats`]
    /// and [`TimeSignature::beat_type`] already fall back to a single
    /// quarter for it, and dividing by that answers the same quarter here.
    pub fn beat_length(&self) -> Beats {
        let beat_type = self.beat_type().max(1) as i64;
        let beats = self.beats().max(1) as i64;
        let compound = beat_type >= 8 && beats >= 3 && beats % 3 == 0;
        if compound {
            Beats::new(3, beat_type)
        } else {
            Beats::new(1, beat_type)
        }
    }
}

/// The barline drawn at one edge of a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EndingStop {
    /// Turned down at its right end, closing the bar off.
    Hooked,
    /// Left open, which is what a last time asks for.
    Open,
}

/// Which way a stem points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StemDirection {
    /// Chosen by the engraver from the notes' staff positions.
    #[default]
    Automatic,
    Up,
    Down,
    /// Explicitly stemless, as MusicXML's `<stem>none</stem>`.
    None,
}

/// How a breath mark is drawn: MusicXML `<breath-mark>` content. An empty
/// one reads as `Comma`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BreathShape {
    Comma,
    Tick,
    UpBow,
    Salzedo,
}

/// How a caesura is drawn: MusicXML `<caesura>` content. An empty one reads
/// as `Normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CaesuraShape {
    Normal,
    Thick,
    Short,
    Curved,
    Single,
}

/// The shape drawn around a rehearsal mark: MusicXML `<rehearsal enclosure>`.
/// Only the shapes the engraver draws are kept: `square` and `rectangle` read
/// as `Rectangle`, `circle` and `oval` as `Circle`, and any other shape as
/// `Rectangle`, because MusicXML's default is a square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Enclosure {
    None,
    Rectangle,
    Circle,
}

/// Which way the end of a line bracket turns: MusicXML `<bracket line-end>`.
/// The ends `both` and `arrow` have no counterpart and read as `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LineEnd {
    None,
    Up,
    Down,
}

/// How long the curve out of a note is: MusicXML `line-length`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SlideLength {
    Short,
    Medium,
    Long,
}

/// A mark on a single note saying how it is to be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Articulation {
    Staccato,
    Staccatissimo,
    Accent,
    /// The vertical wedge, written `strong-accent` in MusicXML.
    Marcato,
    Tenuto,
    /// A breath after the note. Drawn between the note and the next onset of
    /// its voice, above the staff, not over the note like the marks above.
    BreathMark(BreathShape),
    /// A break in the sound after the note. Placed as a breath mark is, but
    /// standing on the staff's top lines.
    Caesura(CaesuraShape),
    /// An up-bow: MusicXML `up-bow`, the bow moving from the tip to the frog.
    UpBow,
    /// A down-bow: MusicXML `down-bow`, the bow moving from the frog to the tip.
    DownBow,
    /// A stroke off the string: the upright stroke, as opposed to the dot of a
    /// staccato or the wedge of a staccatissimo.
    Spiccato,
    /// An accent that swells and falls back: MusicXML `soft-accent`.
    SoftAccent,
    /// Leans on the note.
    Stress,
    /// Plays the note lighter than its place in the bar would.
    Unstress,
    /// The small ring of a harmonic. A diamond notehead is a separate thing.
    Harmonic,
    /// The zero of an open string.
    OpenString,
    ThumbPosition,
    /// A pizzicato that lets the string snap back on the fingerboard.
    SnapPizzicato,
    /// Pluck with the fingernails.
    Fingernails,
    /// The plus: a stopped horn, a left-hand pizzicato or a closed hi-hat,
    /// which MusicXML writes alike as `stopped`.
    Stopped,
    /// Half stopped or half open: MusicXML `half-muted`.
    HalfStopped,
    /// The ring of an open brass note or hi-hat.
    Open,
    DoubleTongue,
    TripleTongue,
    /// A slide into the note from below.
    Scoop,
    /// A slide into the note from above.
    Plop,
    /// A slide up out of the note.
    Doit(SlideLength),
    /// A slide down out of the note: MusicXML `falloff`.
    Falloff(SlideLength),
}

impl Articulation {
    /// Whether the mark is drawn after the note rather than over it, as a
    /// mark of its own between this note and the next. A note draws one such
    /// mark, so one put on takes the place of another.
    ///
    /// A doit or a falloff leaves the note rather than follows it, and stands
    /// with a breath mark; see [`Articulation::ends_the_note`].
    pub const fn follows_the_note(self) -> bool {
        matches!(self, Self::BreathMark(_) | Self::Caesura(_))
    }

    /// Whether the mark is a curve drawn beside the notehead: a scoop or plop
    /// into the note, or a doit or falloff out of it.
    pub const fn is_slide(self) -> bool {
        matches!(
            self,
            Self::Scoop | Self::Plop | Self::Doit(_) | Self::Falloff(_)
        )
    }

    /// Whether the mark is heard at the end of the note, so that the last
    /// piece of a note cut in several takes it. Every other mark stays with
    /// the attack, on the first piece.
    pub const fn ends_the_note(self) -> bool {
        self.follows_the_note() || matches!(self, Self::Doit(_) | Self::Falloff(_))
    }

    /// Whether the mark is a sign for a string, wind or percussion player,
    /// which MusicXML holds in `<technical>` where the others are
    /// `<articulations>`.
    pub const fn is_technical(self) -> bool {
        matches!(
            self,
            Self::UpBow
                | Self::DownBow
                | Self::Harmonic
                | Self::OpenString
                | Self::ThumbPosition
                | Self::SnapPizzicato
                | Self::Fingernails
                | Self::Stopped
                | Self::HalfStopped
                | Self::Open
                | Self::DoubleTongue
                | Self::TripleTongue
        )
    }

    /// Whether the mark stands outside the staff, clear of any fingering,
    /// instead of against the notehead. Stress and unstress do too, though
    /// MusicXML does not count them as technical.
    pub const fn stands_outside_staff(self) -> bool {
        self.is_technical() || matches!(self, Self::Stress | Self::Unstress)
    }

    /// The SMuFL glyph for this mark on the given side of the note. Breath
    /// marks, caesuras and several player's signs, the bowings among them, have
    /// one shape for both sides and are never turned over below the staff.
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
            (Self::BreathMark(BreathShape::Comma), _) => "breathMarkComma",
            (Self::BreathMark(BreathShape::Tick), _) => "breathMarkTick",
            (Self::BreathMark(BreathShape::UpBow), _) => "breathMarkUpbow",
            (Self::BreathMark(BreathShape::Salzedo), _) => "breathMarkSalzedo",
            (Self::Caesura(CaesuraShape::Normal), _) => "caesura",
            (Self::Caesura(CaesuraShape::Thick), _) => "caesuraThick",
            (Self::Caesura(CaesuraShape::Short), _) => "caesuraShort",
            (Self::Caesura(CaesuraShape::Curved), _) => "caesuraCurved",
            (Self::Caesura(CaesuraShape::Single), _) => "caesuraSingleStroke",
            (Self::UpBow, _) => "stringsUpBow",
            (Self::DownBow, _) => "stringsDownBow",
            (Self::Spiccato, true) => "articStaccatissimoStrokeAbove",
            (Self::Spiccato, false) => "articStaccatissimoStrokeBelow",
            (Self::SoftAccent, true) => "articSoftAccentAbove",
            (Self::SoftAccent, false) => "articSoftAccentBelow",
            (Self::Stress, true) => "articStressAbove",
            (Self::Stress, false) => "articStressBelow",
            (Self::Unstress, true) => "articUnstressAbove",
            (Self::Unstress, false) => "articUnstressBelow",
            (Self::Harmonic, _) => "stringsHarmonic",
            (Self::OpenString, _) => "fingering0",
            (Self::ThumbPosition, _) => "stringsThumbPosition",
            (Self::SnapPizzicato, true) => "pluckedSnapPizzicatoAbove",
            (Self::SnapPizzicato, false) => "pluckedSnapPizzicatoBelow",
            (Self::Fingernails, _) => "pluckedWithFingernails",
            (Self::Stopped, _) => "brassMuteClosed",
            // The ring with a stroke through it, as Finale draws it, not the
            // plus in a ring of `brassMuteHalfClosed`.
            (Self::HalfStopped, _) => "pictHalfOpen2",
            (Self::Open, _) => "brassMuteOpen",
            (Self::DoubleTongue, true) => "doubleTongueAbove",
            (Self::DoubleTongue, false) => "doubleTongueBelow",
            (Self::TripleTongue, true) => "tripleTongueAbove",
            (Self::TripleTongue, false) => "tripleTongueBelow",
            (Self::Scoop, _) => "brassScoop",
            (Self::Plop, _) => "brassPlop",
            (Self::Doit(SlideLength::Short), _) => "brassDoitShort",
            (Self::Doit(SlideLength::Medium), _) => "brassDoitMedium",
            (Self::Doit(SlideLength::Long), _) => "brassDoitLong",
            (Self::Falloff(SlideLength::Short), _) => "brassFallLipShort",
            (Self::Falloff(SlideLength::Medium), _) => "brassFallLipMedium",
            (Self::Falloff(SlideLength::Long), _) => "brassFallLipLong",
        }
    }
}

/// Which side of the notes a curve or a mark is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Placement {
    Above,
    Below,
}

/// How a glissando's line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GlissandoLine {
    Straight,
    Wavy,
    Dashed,
    Dotted,
}

/// What kind of curve a [`Spanner`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SpannerKind {
    /// Holds one note on into the next, so its ends are notes.
    Tie,
    /// Draws a phrase over a run of chords, so its ends are chords.
    Slur,
    /// An 8va/8vb/15ma/15mb line over a run of chords. `octaves` is how
    /// many octaves nearer the staff the notes are drawn than their pitch
    /// would place them: +1 is 8va (line above, notes drawn an octave
    /// lower), −1 is 8vb. The notes keep the pitch they sound at, so
    /// removing the line puts them back where that pitch belongs.
    OctaveLine { octaves: i8 },
    /// A trill's wavy line over a run of chords. Its ends are chords: the
    /// first and the last under the line. The `tr` itself, when written, is
    /// the start chord's [`Ornament`]; a line may also stand without one.
    TrillLine,
    /// A line from one notehead to another, so its ends are notes, as a tie's
    /// are. MusicXML `<slide>` reads as one too: the two are drawn alike.
    Glissando { line: GlissandoLine },
}

/// A curve running between two events, held as one thing.
///
/// An interchange format writes a curve as a mark at each of its ends and
/// leaves the reader to work out which two belong together. Naming both ends
/// once is what lets a curve be deleted, moved or given a side of its own —
/// none of which is a single act while it is two flags in two places — and it
/// is what lets a curve leave one staff of a part and land on another.
///
/// Held on the [`Part`], because a curve never crosses parts and a staff is
/// exactly the boundary it does cross.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Spanner {
    #[serde(default)]
    pub id: Id,
    pub kind: SpannerKind,
    /// A tie or a glissando names two notes; a slur names two chords.
    pub from: Id,
    pub to: Id,
    /// Set only when the source asked for a side; otherwise the engraver picks
    /// the side away from the stems.
    #[serde(default)]
    pub placement: Option<Placement>,
    /// Drawn in dashes. Only a slur reads it: a flag and not part of
    /// [`SpannerKind::Slur`], so that a dashed slur compares as a slur.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dashed: bool,
}

impl Spanner {
    /// A curve between two things, on whichever side the engraver chooses.
    pub fn new(kind: SpannerKind, from: Id, to: Id) -> Self {
        Self {
            id: Id::UNASSIGNED,
            kind,
            from,
            to,
            placement: None,
            dashed: false,
        }
    }

    pub fn with_placement(self, placement: Option<Placement>) -> Self {
        Self { placement, ..self }
    }
}

/// Which way a hairpin opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hairpin {
    /// Opening rightwards: get louder.
    Crescendo,
    /// Closing rightwards: get softer.
    Diminuendo,
}

/// Whether `text` is one of the dynamics MusicXML has an element for, which
/// are also the ones engraved in dynamic letters where they stand among words.
pub fn is_dynamic_name(text: &str) -> bool {
    matches!(
        text,
        "p" | "pp"
            | "ppp"
            | "pppp"
            | "ppppp"
            | "pppppp"
            | "f"
            | "ff"
            | "fff"
            | "ffff"
            | "fffff"
            | "ffffff"
            | "mp"
            | "mf"
            | "sf"
            | "sfp"
            | "sfpp"
            | "fp"
            | "rf"
            | "rfz"
            | "sfz"
            | "sffz"
            | "fz"
            | "n"
            | "pf"
            | "sfzp"
    )
}

/// The letters that a character of SMuFL's dynamics range draws, by the glyph
/// names (`dynamicPiano` to `dynamicRinforzando2`). The hairpins and
/// separators after them spell nothing.
pub fn smufl_dynamic_letters(glyph: char) -> Option<&'static str> {
    Some(match glyph {
        '\u{E520}' => "p",
        '\u{E521}' => "m",
        '\u{E522}' => "f",
        '\u{E523}' => "r",
        '\u{E524}' => "s",
        '\u{E525}' => "z",
        '\u{E526}' => "n",
        '\u{E527}' => "pppppp",
        '\u{E528}' => "ppppp",
        '\u{E529}' => "pppp",
        '\u{E52A}' => "ppp",
        '\u{E52B}' => "pp",
        '\u{E52C}' => "mp",
        '\u{E52D}' => "mf",
        '\u{E52E}' => "pf",
        '\u{E52F}' => "ff",
        '\u{E530}' => "fff",
        '\u{E531}' => "ffff",
        '\u{E532}' => "fffff",
        '\u{E533}' => "ffffff",
        '\u{E534}' => "fp",
        '\u{E535}' => "fz",
        '\u{E536}' => "sf",
        '\u{E537}' => "sfp",
        '\u{E538}' => "sfpp",
        '\u{E539}' => "sfz",
        '\u{E53A}' => "sfzp",
        '\u{E53B}' => "sffz",
        '\u{E53C}' => "rf",
        '\u{E53D}' => "rfz",
        _ => return None,
    })
}

/// Something written against the music rather than sounded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
        #[serde(default)]
        italic: bool,
        #[serde(default)]
        bold: bool,
        /// The point size the source set the text at, in hundredths of a
        /// point. `None` draws at the engraver's own size.
        #[serde(default)]
        size: Option<u16>,
    },
    /// Where a hairpin opens. The `number` tells overlapping hairpins apart,
    /// as a slur's does; sources that never overlap them write 1 throughout.
    HairpinStart { number: u8, shape: Hairpin },
    /// Where the hairpin of that number closes. Which way it opened is only
    /// recorded at its start, which is where the source puts it too.
    HairpinStop { number: u8 },
    /// Where a line of dashes opens: the extension of the words written just
    /// before it at the same spot ("ritard. - - -"), or a bare line where there
    /// are none. `number` tells overlapping lines apart, as a hairpin's does.
    DashesStart { number: u8 },
    /// Where the line of dashes of that number ends.
    DashesStop { number: u8 },
    /// The sustaining pedal going down. `line` asks for the bracket that runs
    /// under the passage rather than the word Ped., which is the source's
    /// choice and not the engraver's: the two say the same thing but a reader
    /// follows them differently.
    PedalDown { line: bool },
    /// The pedal coming up.
    PedalUp,
    /// The pedal released and taken again without a break in the sound.
    PedalChange,
    /// A chord name. Drawn on a row of its own, nearest the staff.
    Harmony(Harmony),
    /// The sign a "dal segno" returns to.
    Segno,
    /// The sign that marks a coda, and where "to coda" leaves from.
    Coda,
    /// A metronome mark: `beat` with `dots` augmentation dots equals
    /// `per_minute`. The rate is text because sources write "c. 120" and
    /// "120-132" as well as plain numbers.
    Metronome {
        beat: NoteValue,
        dots: u8,
        per_minute: String,
        parentheses: bool,
    },
    /// A rehearsal mark, such as "A" or "12", in the enclosure the source asked
    /// for.
    Rehearsal { text: String, enclosure: Enclosure },
    /// Where a line bracket opens. The `number` tells overlapping brackets
    /// apart, as a hairpin's does; `end` is how the opening end turns.
    /// `dashed` is how the whole line is drawn: the start decides, and the
    /// end has nothing to say.
    BracketStart {
        number: u8,
        end: LineEnd,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        dashed: bool,
    },
    /// Where the line bracket of that number closes, and how its end turns.
    BracketStop { number: u8, end: LineEnd },
}

/// A chord name printed above the music: the harmony from this point on,
/// spelled as a root, a quality and an optional bass note.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Harmony {
    pub root: HarmonyNote,
    pub kind: ChordKind,
    /// How the source spelled the quality (MusicXML's `<kind text>`),
    /// printed in place of the default spelling. `Some("")` prints nothing
    /// after the root, which is how a plain major chord is usually written.
    #[serde(default)]
    pub text: Option<String>,
    /// The note after the slash.
    #[serde(default)]
    pub bass: Option<HarmonyNote>,
    /// Notes added to, altered in or left out of the chord `kind` names.
    #[serde(default)]
    pub degrees: Vec<Degree>,
}

impl Harmony {
    /// Moves the root and bass the way a written note moves under
    /// `transpose`; MusicXML writes a transposing part's `<harmony>` in the
    /// part's written key, so a chord name never changes on its own — this
    /// is for a caller that respells a part's written notes and must keep
    /// its chord names agreeing with them.
    ///
    /// `kind`, `text` and `degrees` describe the chord's shape, not its
    /// pitch, so they carry over unchanged.
    pub fn transposed(&self, transpose: Transpose) -> Self {
        Self {
            root: self.root.transposed(transpose),
            bass: self.bass.map(|bass| bass.transposed(transpose)),
            ..self.clone()
        }
    }
}

/// A root or bass: a letter and its accidental, with no octave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HarmonyNote {
    pub step: Step,
    /// Semitones, as MusicXML's `root-alter`; 0 is natural.
    #[serde(default)]
    pub alter: i8,
}

impl HarmonyNote {
    /// Moves this root or bass the way a written note moves under
    /// `transpose`: the letter follows the diatonic distance, and the
    /// alteration is then whatever keeps the chromatic distance exact.
    ///
    /// There is no octave to carry, so `transpose.octave_change` plays no
    /// part here.
    pub fn transposed(&self, transpose: Transpose) -> Self {
        // Pitch class arithmetic, worked out through `Pitch` (fixing an
        // octave that cancels out) rather than a second table of semitones
        // per step.
        let pitch_class =
            |step: Step, alter: i8| Pitch::new(step, alter, 4).midi_number().rem_euclid(12);
        let step =
            Step::from_diatonic_index(self.step.diatonic_index() + i32::from(transpose.diatonic));
        let target =
            (pitch_class(self.step, self.alter) + i32::from(transpose.chromatic)).rem_euclid(12);
        let natural = pitch_class(step, 0);
        let alter = match target - natural {
            diff if diff > 6 => diff - 12,
            diff if diff < -6 => diff + 12,
            diff => diff,
        };
        Self {
            step,
            alter: alter as i8,
        }
    }
}

/// The chord quality, one variant per MusicXML `<kind>` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChordKind {
    Major,
    Minor,
    Augmented,
    Diminished,
    Dominant,
    MajorSeventh,
    MinorSeventh,
    DiminishedSeventh,
    AugmentedSeventh,
    HalfDiminished,
    MajorMinor,
    MajorSixth,
    MinorSixth,
    DominantNinth,
    MajorNinth,
    MinorNinth,
    Dominant11th,
    Major11th,
    Minor11th,
    Dominant13th,
    Major13th,
    Minor13th,
    SuspendedSecond,
    SuspendedFourth,
    Neapolitan,
    Italian,
    French,
    German,
    Pedal,
    Power,
    Tristan,
    /// `other`, or a kind this model does not know: the spelling is only in
    /// `Harmony::text`.
    Other,
    /// `none`: no chord (printed N.C.).
    None,
}

/// One degree added to, altered in or removed from a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Degree {
    /// 9 for a ninth.
    pub value: u8,
    /// Semitones; -1 prints a flat before the number.
    #[serde(default)]
    pub alter: i8,
    pub kind: DegreeKind,
    /// False when the source hides it, usually because `text` already
    /// spells it.
    #[serde(default = "shown")]
    pub printed: bool,
}

/// How a degree changes the chord it is added to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DegreeKind {
    Add,
    Alter,
    Subtract,
}

/// A direction and the side of the staff it belongs on.
///
/// Directions hang off the event they precede rather than off a position in
/// the measure. A dynamic belongs to the note it marks, and stays with it when
/// the music around it is edited; a time it merely sat at would have to be
/// renumbered by every insertion.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Direction {
    pub kind: DirectionKind,
    /// Set only when the source asked for a side; otherwise dynamics go below
    /// the staff and words above it.
    #[serde(default)]
    pub placement: Option<Placement>,
    /// Where the source drew this direction's baseline, in tenths of a staff
    /// space above the top line of its staff (MusicXML `default-y`; negative
    /// below the top line). `None` where the source did not say. The engraver
    /// reads it as the order directions at one spot stack in, places words
    /// by it only where it lies inside the staff, and draws a line bracket
    /// between the heights of its two ends where both have one.
    #[serde(default)]
    pub source_height: Option<i32>,
    /// Where the direction falls, in whole notes from the onset of the event
    /// it hangs on; negative when it was written before that event. Zero
    /// unless the source wrote it between onsets.
    #[serde(default)]
    pub offset: Beats,
    /// How far the source moved the direction sideways from where its
    /// moment falls, in tenths of a staff space, positive to the right.
    #[serde(default)]
    pub shift: i32,
    /// Which part of the direction stands at its position (MusicXML
    /// `halign`). `None` keeps the kind's own convention: a dynamic, segno or
    /// coda centred on its note's head, words starting at the note.
    #[serde(default)]
    pub align: Option<DirectionAlign>,
}

/// Words that tell the players of one staff how to play, without their full
/// stops. Printed like an alteration of the tempo, but never one.
const TECHNIQUE_WORDS: [&str; 25] = [
    "arco",
    "cantabile",
    "div",
    "divisi",
    "dolce",
    "espr",
    "espress",
    "espressivo",
    "legato",
    "legg",
    "leggiero",
    "legno",
    "marc",
    "marcato",
    "pizz",
    "pizzicato",
    "pont",
    "sim",
    "simile",
    "solo",
    "sord",
    "stacc",
    "staccato",
    "tasto",
    "unis",
];

/// Whether any whole word of `text` is one of [`TECHNIQUE_WORDS`].
fn names_a_technique(text: &str) -> bool {
    text.split(|ch: char| !ch.is_alphabetic()).any(|word| {
        TECHNIQUE_WORDS
            .iter()
            .any(|known| word.eq_ignore_ascii_case(known))
    })
}

/// Words that change the tempo or the way an instrument is handled. Not
/// [`TECHNIQUE_WORDS`], which also holds "dolce" and its like: that list says
/// whose words they are, and this one whether they read after a dynamic.
const NOT_EXPRESSION_WORDS: [&str; 36] = [
    "accel",
    "accelerando",
    "allarg",
    "allargando",
    "mosso",
    "rall",
    "rallentando",
    "rit",
    "ritard",
    "ritardando",
    "riten",
    "ritenuto",
    "rubato",
    "stringendo",
    "tempo",
    "arco",
    "div",
    "divisi",
    "legno",
    "muta",
    "mute",
    "muted",
    "open",
    "pizz",
    "pizzicato",
    "pont",
    "ponticello",
    "soli",
    "solo",
    "sord",
    "sordino",
    "tasto",
    "tutti",
    "unis",
    "vib",
    "vibrato",
];

/// Whether italic words say how to play, as "dolce" does, and not how fast, as
/// "rit." does, nor with what technique. The model has no category for words,
/// so they are told by what they name.
pub fn is_expression(text: &str) -> bool {
    !is_sign_words(text)
        && !text.split(|ch: char| !ch.is_alphabetic()).any(|word| {
            NOT_EXPRESSION_WORDS
                .iter()
                .any(|known| word.eq_ignore_ascii_case(known))
        })
}

/// Whether `text` is a guitar position alone, a Roman numeral that is printed
/// bold as tempo words are. "I" is left out, which more often labels a part of
/// the piece.
pub fn is_position(text: &str) -> bool {
    [
        "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII", "XIII", "XIV", "XV",
        "XVI", "XVII", "XVIII", "XIX",
    ]
    .contains(&text.trim().trim_end_matches('.'))
}

/// The bold words that stand for the repeat signs which are not symbols: "To
/// Coda", "Fine", "D.C. al Fine", "D.C. al Coda", "D.S. al Fine" and "D.S. al
/// Coda".
pub const SIGN_WORDS: [&str; 6] = [
    "To Coda",
    "Fine",
    "D.C. al Fine",
    "D.C. al Coda",
    "D.S. al Fine",
    "D.S. al Coda",
];

/// Whether `text` is one of [`SIGN_WORDS`], in whatever case.
pub fn is_sign_words(text: &str) -> bool {
    let text = text.trim();
    SIGN_WORDS
        .iter()
        .any(|words| text.eq_ignore_ascii_case(words))
}

/// What a text that names a gradual change of tempo asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempoChange {
    Slower,
    Faster,
    /// It names a change and asks for none: "no rit.", "senza rit." and "rit.
    /// last time", which every pass would otherwise have.
    Refused,
}

/// The gradual change of tempo `text` names, if it has a whole word that does.
/// Playback slows by it, and a part without the staff prints it.
pub fn tempo_change(text: &str) -> Option<TempoChange> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text
        .split(|ch: char| !ch.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect();
    let change = words.iter().find_map(|word| match *word {
        "rit" | "ritard" | "ritardando" | "ritenuto" | "rall" | "rallentando" | "allargando" => {
            Some(TempoChange::Slower)
        }
        "accel" | "accelerando" | "stringendo" => Some(TempoChange::Faster),
        _ => None,
    })?;
    let refused = words
        .iter()
        .any(|word| matches!(*word, "no" | "senza" | "time"));
    Some(if refused {
        TempoChange::Refused
    } else {
        change
    })
}

/// Words set as an alteration of the tempo: italic, above the staff, and naming
/// no technique.
fn is_alteration(direction: &Direction) -> bool {
    matches!(
        direction.kind,
        DirectionKind::Words {
            ref text,
            italic: true,
            bold: false,
            ..
        } if direction.placement == Some(Placement::Above) && !names_a_technique(text)
    )
}

/// Whether a part without its staff prints `directions[index]` too: what is for
/// the score, and a change of tempo whose words open a line, which would
/// otherwise leave the other parts as soon as it got one. The line stays with
/// its staff.
fn is_repeated_in_parts(directions: &[Direction], index: usize) -> bool {
    let changes = |direction: &Direction| {
        matches!(&direction.kind, DirectionKind::Words { text, .. }
            if matches!(tempo_change(text), Some(TempoChange::Slower | TempoChange::Faster)))
    };
    is_for_the_score(directions, index)
        || directions.get(index).is_some_and(|direction| {
            is_alteration(direction) && changes(direction) && opens_a_line(directions, index)
        })
}

/// Whether `directions[index]` is for every player rather than for its staff.
///
/// The model has no category for words, so they are told by what is printed:
/// tempo words are as [`is_tempo_words`] has them, and an alteration such as
/// "rit." is italic and set above, unless it names a technique such as
/// "pizz.". Words that open a line of dashes or a bracket belong to that line.
pub fn is_for_the_score(directions: &[Direction], index: usize) -> bool {
    let Some(direction) = directions.get(index) else {
        return false;
    };
    match direction.kind {
        DirectionKind::Rehearsal { .. }
        | DirectionKind::Metronome { .. }
        | DirectionKind::Segno
        | DirectionKind::Coda => true,
        DirectionKind::Words { .. } => {
            is_tempo_words(directions, index)
                || is_alteration(direction) && !opens_a_line(directions, index)
        }
        _ => false,
    }
}

/// Whether `directions[index]` is the words of a tempo: bold and upright but
/// for a guitar position, or right before their metronome mark.
pub fn is_tempo_words(directions: &[Direction], index: usize) -> bool {
    let Some(direction) = directions.get(index) else {
        return false;
    };
    let DirectionKind::Words {
        ref text,
        italic,
        bold,
        ..
    } = direction.kind
    else {
        return false;
    };
    let beside_metronome = directions.get(index + 1).is_some_and(|next| {
        matches!(next.kind, DirectionKind::Metronome { .. })
            && next.offset == direction.offset
            && next.align.is_none()
    });
    let marked = bold && !italic && !is_position(text);
    (marked || beside_metronome) && !opens_a_line(directions, index)
}

fn opens_a_line(directions: &[Direction], index: usize) -> bool {
    matches!(
        directions.get(index + 1).map(|next| &next.kind),
        Some(DirectionKind::DashesStart { .. } | DirectionKind::BracketStart { .. })
    )
}

/// How good an event sounding from `onset` to `end` is for hanging a mark that
/// stands at `moment` of its bar; the lowest rank wins. The event starting
/// there, else the one sounding there, else the last to start before; then the
/// lowest voice.
pub fn host_rank(onset: Beats, end: Beats, voice: u8, moment: Beats) -> (u8, Beats, u8) {
    let (class, away) = if onset == moment {
        (0, Beats::default())
    } else if onset < moment && moment < end {
        (1, Beats::default())
    } else if onset < moment {
        (2, moment - onset)
    } else {
        (3, onset - moment)
    };
    (class, away, voice)
}

/// An event of a bar, where it is and when it sounds.
struct Timed<'a> {
    voice: usize,
    number: u8,
    index: usize,
    onset: Beats,
    end: Beats,
    event: &'a Event,
}

/// The events of each bar of a staff.
fn timed(staff: &Staff) -> Vec<Vec<Timed<'_>>> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            let mut events = Vec::new();
            for (voice, held) in measure.voices.iter().enumerate() {
                let mut onset = Beats::default();
                for (index, event) in held.events.iter().enumerate() {
                    let end = onset + event.whole_notes(&time);
                    events.push(Timed {
                        voice,
                        number: held.number,
                        index,
                        onset,
                        end,
                        event,
                    });
                    onset = end;
                }
            }
            events
        })
        .collect()
}

/// The words the metronome mark at `directions[index]` is written with: those
/// right before it, else other tempo words at its offset.
fn metronome_words(directions: &[Direction], index: usize) -> Option<usize> {
    if !matches!(directions[index].kind, DirectionKind::Metronome { .. }) {
        return None;
    }
    // Right-aligned words are "Fine" and the like, which end a bar.
    let usable = |at: usize| {
        is_tempo_words(directions, at) && directions[at].align != Some(DirectionAlign::Right)
    };
    index
        .checked_sub(1)
        .filter(|&before| usable(before))
        .or_else(|| {
            (0..directions.len())
                .find(|&at| directions[at].offset == directions[index].offset && usable(at))
        })
}

/// Where each direction of an event stands in its bar. A metronome mark stands
/// with its words: the engraver draws it beside them whatever its own offset,
/// which an import may set for playback alone.
fn moments<'a>(timed: &Timed<'a>) -> impl Iterator<Item = (usize, Beats)> + use<'a> {
    let (onset, directions) = (timed.onset, timed.event.directions());
    (0..directions.len()).map(move |index| {
        let at = metronome_words(directions, index).unwrap_or(index);
        (index, onset + directions[at].offset)
    })
}

/// Whether two marks of one bar say the same thing, so that one is enough.
/// Words are told apart by what they say, so that "Allegro" and "Fine" both
/// stay, and signs and words count once in a bar wherever they stand in it.
fn repeats((first, at): (&DirectionKind, Beats), (second, then): (&DirectionKind, Beats)) -> bool {
    match (first, second) {
        (DirectionKind::Rehearsal { .. }, DirectionKind::Rehearsal { .. })
        | (DirectionKind::Metronome { .. }, DirectionKind::Metronome { .. }) => at == then,
        (DirectionKind::Segno, DirectionKind::Segno)
        | (DirectionKind::Coda, DirectionKind::Coda) => true,
        (DirectionKind::Words { text, .. }, DirectionKind::Words { text: other, .. }) => {
            text.trim().to_lowercase() == other.trim().to_lowercase()
        }
        _ => false,
    }
}

/// A mark for every player as another part holds it: words, a sign or
/// rehearsal mark, or a metronome mark with its words.
struct Shared {
    bar: usize,
    moment: Beats,
    words: Option<Direction>,
    mark: Option<Direction>,
    /// The engraver sets the metronome mark beside its words.
    joined: bool,
}

/// Which part of a direction's box stands at its position along the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DirectionAlign {
    /// The box starts there.
    Left,
    /// The box is centred there.
    Center,
    /// The box ends there.
    Right,
}

/// What a note is, and so where it goes on a staff.
///
/// A drum is not a pitch. Nothing about it sounds at a frequency, transposing
/// it would be meaningless, and it earns its line on the staff by convention
/// rather than by any reading of a clef. Keeping the two apart is what stops a
/// transposition from moving a snare drum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NotePlacement {
    Pitched(Pitch),
    /// An instrument with no pitch of its own.
    ///
    /// MusicXML gives the position as a step and octave read as if the staff
    /// carried a treble clef, whatever clef it actually carries; where the
    /// source says nothing, the note goes on the middle line, which is what a
    /// one-line staff wants. The step and octave are kept as written rather
    /// than resolved to a line, because resolving needs a clef and the clef is
    /// the engraver's to know.
    Unpitched {
        #[serde(default)]
        display: Option<(Step, i8)>,
        /// The General MIDI drum key it sounds as, where the source says. A
        /// line of a staff means a different drum in every score, so the place
        /// alone can only be guessed from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sound: Option<u8>,
    },
}

impl NotePlacement {
    /// The pitch this sounds at, if it sounds at one.
    pub fn pitch(self) -> Option<Pitch> {
        match self {
            Self::Pitched(pitch) => Some(pitch),
            Self::Unpitched { .. } => None,
        }
    }
}

/// Finger numbers written against one note.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Fingering {
    /// As the source spells it ("3", "12"). Never empty: the reader drops an
    /// empty one.
    pub text: String,
    /// Set only when the source asked for a side.
    #[serde(default)]
    pub placement: Option<Placement>,
}

/// A single written note, always part of a [`Chord`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    #[serde(default)]
    pub id: Id,
    pub placement: NotePlacement,
    /// The shape the head is drawn in. Beside the placement rather than inside
    /// it, because MusicXML writes `<notehead>` for pitched notes too — a ghost
    /// note and a harmonic both want one.
    #[serde(default)]
    pub head: NoteheadShape,
    /// Whether the head is filled, where the source says so against what the
    /// note value would choose: `Some(false)` draws a short note with an open
    /// head, `Some(true)` a half or whole note with a black one.
    #[serde(default)]
    pub filled: Option<bool>,
    /// The accidental to draw, if any. Independent of the pitch's own
    /// alteration, which says what the note sounds like rather than what is
    /// printed.
    #[serde(default)]
    pub accidental: Option<Accidental>,
    /// Whether the head is printed. A chord all of whose notes are unprinted
    /// is not drawn at all but keeps its time; see [`Chord::is_hidden`].
    #[serde(default = "shown")]
    pub visible: bool,
    /// The finger to play the note with. Only the first plain fingering of the
    /// source is kept, so a note has one.
    #[serde(default)]
    pub fingering: Option<Fingering>,
    /// Whether the accidental is drawn between parentheses, which is how a
    /// source marks a reminder or an editorial suggestion. Without an
    /// accidental it means nothing.
    #[serde(default)]
    pub accidental_parentheses: bool,
}

impl Note {
    pub fn new(pitch: Pitch) -> Self {
        Self::placed(NotePlacement::Pitched(pitch))
    }

    /// The pitch this note sounds at, if it has one.
    pub fn pitch(&self) -> Option<Pitch> {
        self.placement.pitch()
    }

    pub fn placed(placement: NotePlacement) -> Self {
        Self {
            id: Id::UNASSIGNED,
            placement,
            head: NoteheadShape::Normal,
            filled: None,
            accidental: None,
            visible: true,
            fingering: None,
            accidental_parentheses: false,
        }
    }
}

/// The shape of a fermata. MusicXML's `double-dot`, `half-curve`, `curlew`
/// and anything unknown read as `Normal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FermataShape {
    #[default]
    Normal,
    /// `angled` in MusicXML: a shorter pause.
    Short,
    /// `square`: a longer pause.
    Long,
    /// `double-angled`.
    VeryShort,
    /// `double-square`.
    VeryLong,
}

impl FermataShape {
    /// The SMuFL glyph for this shape on the given side.
    pub const fn glyph_name(self, above: bool) -> &'static str {
        match (self, above) {
            (Self::Normal, true) => "fermataAbove",
            (Self::Normal, false) => "fermataBelow",
            (Self::Short, true) => "fermataShortAbove",
            (Self::Short, false) => "fermataShortBelow",
            (Self::Long, true) => "fermataLongAbove",
            (Self::Long, false) => "fermataLongBelow",
            (Self::VeryShort, true) => "fermataVeryShortAbove",
            (Self::VeryShort, false) => "fermataVeryShortBelow",
            (Self::VeryLong, true) => "fermataVeryLongAbove",
            (Self::VeryLong, false) => "fermataVeryLongBelow",
        }
    }
}

/// A pause held over one event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Fermata {
    #[serde(default)]
    pub shape: FermataShape,
    /// `Some` when the source said which way up: MusicXML's `upright` is
    /// `Above`, `inverted` is `Below`. `None` leaves it to the engraver,
    /// which draws it above.
    #[serde(default)]
    pub placement: Option<Placement>,
}

/// Which ornament a chord carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OrnamentKind {
    /// `tr`: MusicXML `trill-mark`.
    Trill,
    /// The zigzag crossed by a vertical stroke (lower mordent): MusicXML
    /// `mordent`.
    Mordent,
    /// The zigzag without the stroke (upper mordent, Pralltriller):
    /// MusicXML `inverted-mordent`, which SMuFL calls a short trill.
    InvertedMordent,
    /// MusicXML `turn`.
    Turn,
    /// MusicXML `inverted-turn`.
    InvertedTurn,
    /// MusicXML `delayed-turn`: a turn drawn after the note, between its
    /// onset and the next one.
    DelayedTurn,
    /// MusicXML `delayed-inverted-turn`.
    DelayedInvertedTurn,
    /// MusicXML `turn` with `slash="yes"`.
    SlashedTurn,
}

impl OrnamentKind {
    /// The SMuFL glyph. Ornament glyphs have no above/below forms.
    pub const fn glyph_name(self) -> &'static str {
        match self {
            Self::Trill => "ornamentTrill",
            Self::Mordent => "ornamentMordent",
            Self::InvertedMordent => "ornamentShortTrill",
            Self::Turn | Self::DelayedTurn => "ornamentTurn",
            Self::InvertedTurn | Self::DelayedInvertedTurn => "ornamentTurnInverted",
            Self::SlashedTurn => "ornamentTurnSlash",
        }
    }

    /// Whether the mark is drawn between this chord and the next onset of
    /// its voice rather than over the chord.
    pub const fn is_delayed(self) -> bool {
        matches!(self, Self::DelayedTurn | Self::DelayedInvertedTurn)
    }
}

/// An ornament written over (or under) a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ornament {
    /// Which ornament this is.
    pub kind: OrnamentKind,
    /// `Some` when the source said which side. `None` leaves it to the
    /// engraver, which draws it above whatever the stem does.
    #[serde(default)]
    pub placement: Option<Placement>,
    /// A small accidental drawn above the ornament: it alters the upper
    /// auxiliary note.
    #[serde(default)]
    pub accidental_above: Option<Accidental>,
    /// A small accidental drawn below the ornament: it alters the lower
    /// auxiliary note.
    #[serde(default)]
    pub accidental_below: Option<Accidental>,
}

impl Ornament {
    /// An ornament with no placement and no accidentals.
    pub const fn new(kind: OrnamentKind) -> Self {
        Self {
            kind,
            placement: None,
            accidental_above: None,
            accidental_below: None,
        }
    }
}

/// How a rolled chord is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arpeggio {
    /// A wavy line: roll the chord, bottom note first unless an arrow says
    /// otherwise. `direction` is `Some` only when the source drew an arrow.
    Rolled { direction: Option<RollDirection> },
    /// A square bracket: play the notes together, in a passage where
    /// neighbouring chords are rolled.
    Together,
}

/// Which way an arrow on a rolled chord points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RollDirection {
    /// The arrow points up: play the roll bottom note first, as an
    /// undirected roll does, with the arrow drawn to say so.
    Up,
    /// The arrow points down: play the roll top note first.
    Down,
}

/// Strokes saying a note, or two notes in turn, are repeated fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tremolo {
    /// How many strokes, 1 to 5. The engraver clamps anything outside.
    /// For a two-chord tremolo, only the bars that do not touch the stems.
    pub strokes: u8,
    /// This chord and the next event of its voice alternate: a two-chord
    /// (measured) tremolo. Both chords are written with the value of the
    /// whole tremolo under a 2:1 ratio, so each sounds half of it. The
    /// second chord carries no tremolo of its own. Ignored, and drawn as a
    /// single-note tremolo, when [`Voice::tremolo_partner`] finds no partner.
    #[serde(default)]
    pub alternates_with_next: bool,
}

impl Tremolo {
    /// Strokes through one chord's stem.
    pub const fn single(strokes: u8) -> Self {
        Self {
            strokes,
            alternates_with_next: false,
        }
    }

    /// Strokes between this chord and the next one of its voice.
    pub const fn alternating(strokes: u8) -> Self {
        Self {
            strokes,
            alternates_with_next: true,
        }
    }
}

/// How a tuplet that opens on an event is printed. The defaults leave it to
/// the engraver, which is what every score written before this existed means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct TupletStyle {
    #[serde(default)]
    pub number: TupletNumber,
    #[serde(default)]
    pub bracket: TupletBracket,
    /// Which side of the notes the number and bracket go. `None` puts them
    /// on the stem side.
    #[serde(default)]
    pub placement: Option<Placement>,
}

/// Whether a tuplet's number is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TupletNumber {
    /// The count of notes the tuplet holds, `3` for a triplet.
    #[default]
    Actual,
    Hidden,
}

/// Whether a tuplet's bracket is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TupletBracket {
    /// Wherever the notes are not all under one beam.
    #[default]
    Auto,
    /// Always, over a beam too.
    Shown,
    Hidden,
}

/// The ratio both chords of a two-chord tremolo are written under.
pub const TREMOLO_PAIR_RATIO: TupletRatio = TupletRatio::new(2, 1);

/// One or more noteheads sharing a stem and a duration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chord {
    #[serde(default)]
    pub id: Id,
    pub duration: Duration,
    /// At least one note; a single-element chord is an ordinary note.
    ///
    /// No `serde` default: a chord with nothing in it is not a chord, so a file
    /// that leaves this out is a file to refuse rather than to guess at.
    pub notes: Vec<Note>,
    #[serde(default)]
    pub stem: StemDirection,
    /// How many staves below its voice's own staff the chord is drawn on
    /// (negative: above), within the same part. The chord stays in its
    /// voice, so its rhythm and its beams are untouched; only where it is
    /// drawn moves. Zero for nearly every chord. A shift that leaves the
    /// part is drawn as zero.
    ///
    /// Ties, slurs and directions of a shifted chord stay anchored on the
    /// home staff. Accidental stacking and voice displacement treat the
    /// chord as if it were on its home staff too.
    #[serde(default)]
    pub staff_shift: i8,
    /// Beaming as the source wrote it, one entry per beam level, outermost
    /// first. Empty means the source said nothing, and the engraver groups the
    /// notes by the metre instead.
    #[serde(default)]
    pub beams: Vec<BeamAction>,
    /// Asks for a level beam. One such chord makes the whole group level;
    /// without a beam it does nothing. Apart from `beams`, since one marker
    /// there switches the whole voice to the written grouping.
    #[serde(default)]
    pub flat_beam: bool,
    /// Whether a tuplet opens or closes here. The ratio itself lives on
    /// [`Duration`], which is what the timing needs; these only say where the
    /// bracket and its number belong.
    #[serde(default)]
    pub tuplet_start: bool,
    #[serde(default)]
    pub tuplet_stop: bool,
    /// How the tuplet that opens here is printed; read only where
    /// `tuplet_start` is set.
    #[serde(default)]
    pub tuplet_style: TupletStyle,
    /// Marks written against the chord, outermost last.
    #[serde(default)]
    pub articulations: Vec<Articulation>,
    /// Directions printed at this chord.
    #[serde(default)]
    pub directions: Vec<Direction>,
    /// A clef printed in front of this event. The staff reads in it from
    /// this event's onset on, in every voice, until the next change or
    /// measure that states one. `None` for nearly every event.
    ///
    /// Two voices carrying different changes at the same onset: the first
    /// voice in `measure.voices` order wins.
    #[serde(default)]
    pub clef_change: Option<Clef>,
    /// A fermata over this event. One per event: a source that writes both
    /// an upright and an inverted one on a single note keeps the first.
    #[serde(default)]
    pub fermata: Option<Fermata>,
    /// How the chord is rolled, if at all. Belongs to the one chord: a roll
    /// through both staves of a piano part is drawn as one line per staff.
    #[serde(default)]
    pub arpeggio: Option<Arpeggio>,
    /// A single-note tremolo, or one end of a two-chord (measured) tremolo.
    ///
    /// Single: the chord's duration is its written and its sounding length;
    /// only the drawing and the way it is played change. The stem grows to
    /// leave the strokes clear of the notehead; they are not moved clear of a
    /// flag or beam.
    ///
    /// Pair: see [`Tremolo::alternates_with_next`]. The chord's duration is
    /// twice its sounding length; [`Voice::tremolo_partner`] finds the other
    /// end.
    #[serde(default)]
    pub tremolo: Option<Tremolo>,
    /// The ornament over this chord. One per chord: a source that writes
    /// several keeps the first.
    #[serde(default)]
    pub ornament: Option<Ornament>,
    /// Syllables sung on this chord, one per verse.
    #[serde(default)]
    pub lyrics: Vec<Lyric>,
    /// Ornaments crushed in before this chord, in the order they are played.
    #[serde(default)]
    pub graces: Vec<Grace>,
    /// Whether a hidden chord still keeps a column of its own, so the notes
    /// around it are spaced as though it were there. Ignored while any note
    /// of the chord is printed.
    #[serde(default = "shown")]
    pub spaced_when_hidden: bool,
    /// Whether the chord is drawn at cue size. MusicXML writes this as `<cue/>`
    /// (a cue note, which does not sound) or as `<type size="cue">` alone (a
    /// sounding note drawn small); [`Chord::cue_sounds`] keeps which.
    #[serde(default)]
    pub cue: bool,
    /// Whether a cue-sized chord still sounds: the source gave it a cue size
    /// without marking it as a cue note. Kept so that writing the score out
    /// again does not silence it. The engraver ignores it, and it means nothing
    /// while `cue` is not set.
    #[serde(default)]
    pub cue_sounds: bool,
}

/// Where a syllable falls in the word it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Syllabic {
    /// A word of one syllable.
    #[default]
    Single,
    Begin,
    Middle,
    End,
}

/// One syllable sung on one note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyric {
    /// Which verse it belongs to, counted from one.
    pub number: u8,
    pub text: String,
    #[serde(default)]
    pub syllabic: Syllabic,
    /// Whether the syllable is held on over the notes that follow, which is
    /// drawn as a line running out from it.
    #[serde(default)]
    pub extend: bool,
    #[serde(default)]
    pub align: LyricAlign,
}

/// Where a syllable stands against the notehead it is sung on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LyricAlign {
    /// Centred on the notehead.
    #[default]
    Center,
    /// Starting at the notehead's left edge.
    Left,
    /// Ending at the notehead's right edge.
    Right,
}

impl Chord {
    pub fn single(pitch: Pitch, duration: Duration) -> Self {
        Self {
            id: Id::UNASSIGNED,
            duration,
            notes: vec![Note::new(pitch)],
            stem: StemDirection::Automatic,
            staff_shift: 0,
            beams: Vec::new(),
            flat_beam: false,
            tuplet_start: false,
            tuplet_stop: false,
            tuplet_style: TupletStyle::default(),
            articulations: Vec::new(),
            directions: Vec::new(),
            clef_change: None,
            fermata: None,
            arpeggio: None,
            tremolo: None,
            ornament: None,
            lyrics: Vec::new(),
            graces: Vec::new(),
            spaced_when_hidden: true,
            cue: false,
            cue_sounds: false,
        }
    }

    /// True when no note of the chord is printed.
    pub fn is_hidden(&self) -> bool {
        !self.notes.is_empty() && self.notes.iter().all(|note| !note.visible)
    }
}

/// What one beam level does at one chord.
///
/// A note carries one of these per beam level, so a sixteenth inside an eighth
/// group is `[Continue, ForwardHook]`. The vocabulary is the one interchange
/// formats use, because it is the only lossless way to record a beaming that a
/// human chose rather than one a rule produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BeamAction {
    Begin,
    Continue,
    End,
    /// A stub pointing right, for a short note that starts a subdivision.
    ForwardHook,
    /// A stub pointing left.
    BackwardHook,
}

/// What a printed/visible flag ([`Rest::visible`], [`Note::visible`],
/// [`Chord::spaced_when_hidden`], [`Degree::printed`]) is when a file does not
/// say: shown unless something asks for it not to be.
fn shown() -> bool {
    true
}

/// A silence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rest {
    #[serde(default)]
    pub id: Id,
    pub duration: Duration,
    /// Whether the rest is printed. An unprinted rest still occupies its time,
    /// which is how a voice that starts partway through a measure — or one
    /// whose source hid a rest outright — keeps its later notes in place.
    #[serde(default = "shown")]
    pub visible: bool,
    /// Whether an unprinted rest still keeps a column of its own, so the notes
    /// around it are spaced as though it were there. Set on a rest hidden by
    /// hand, which also tells it from the hidden rests that fill a gap in a
    /// voice. Ignored while the rest is printed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spaced_when_hidden: bool,
    /// See [`Chord::tuplet_start`].
    #[serde(default)]
    pub tuplet_start: bool,
    #[serde(default)]
    pub tuplet_stop: bool,
    /// See [`Chord::tuplet_style`].
    #[serde(default)]
    pub tuplet_style: TupletStyle,
    /// Directions printed at this rest.
    #[serde(default)]
    pub directions: Vec<Direction>,
    /// See [`Chord::clef_change`].
    #[serde(default)]
    pub clef_change: Option<Clef>,
    /// See [`Chord::fermata`].
    #[serde(default)]
    pub fermata: Option<Fermata>,
    /// Whether the rest is drawn at cue size; see [`Chord::cue`].
    #[serde(default)]
    pub cue: bool,
    /// Where the source or the user put the rest, as a step and octave read through the
    /// staff's clef in force (on a percussion staff, as an unpitched note's
    /// display is read). `None`: the engraver's own position.
    #[serde(default)]
    pub position: Option<(Step, i8)>,
}

impl Rest {
    pub fn new(duration: Duration) -> Self {
        Self {
            id: Id::UNASSIGNED,
            duration,
            visible: true,
            spaced_when_hidden: false,
            tuplet_start: false,
            tuplet_stop: false,
            tuplet_style: TupletStyle::default(),
            directions: Vec::new(),
            clef_change: None,
            fermata: None,
            cue: false,
            position: None,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

    /// How long the event lasts. The metre answers for a duration that has no
    /// written value of its own; see [`Duration`].
    pub fn whole_notes(&self, time: &TimeSignature) -> Beats {
        self.duration().whole_notes(time)
    }

    /// The words, dynamics and pedal marks written at this event, which either
    /// kind of event can carry.
    pub fn directions(&self) -> &[Direction] {
        match self {
            Self::Chord(chord) => &chord.directions,
            Self::Rest(rest) => &rest.directions,
        }
    }

    pub fn directions_mut(&mut self) -> &mut Vec<Direction> {
        match self {
            Self::Chord(chord) => &mut chord.directions,
            Self::Rest(rest) => &mut rest.directions,
        }
    }

    /// The clef printed in front of this event, if any. See
    /// [`Chord::clef_change`].
    pub fn clef_change(&self) -> Option<Clef> {
        match self {
            Self::Chord(chord) => chord.clef_change,
            Self::Rest(rest) => rest.clef_change,
        }
    }

    /// Mutable access to [`Event::clef_change`], for an edit that replaces
    /// it.
    pub fn clef_change_mut(&mut self) -> &mut Option<Clef> {
        match self {
            Self::Chord(chord) => &mut chord.clef_change,
            Self::Rest(rest) => &mut rest.clef_change,
        }
    }

    /// The fermata held over this event, if any. See [`Chord::fermata`].
    pub fn fermata(&self) -> Option<Fermata> {
        match self {
            Self::Chord(chord) => chord.fermata,
            Self::Rest(rest) => rest.fermata,
        }
    }

    /// Mutable access to [`Event::fermata`], for an edit that sets or clears
    /// it.
    pub fn fermata_mut(&mut self) -> &mut Option<Fermata> {
        match self {
            Self::Chord(chord) => &mut chord.fermata,
            Self::Rest(rest) => &mut rest.fermata,
        }
    }

    /// What the event itself answers to, which is the chord or the rest rather
    /// than anything inside it.
    pub fn id(&self) -> Id {
        match self {
            Self::Chord(chord) => chord.id,
            Self::Rest(rest) => rest.id,
        }
    }

    /// Every id this event answers to: its own, its notes' and its ornaments'.
    pub fn ids(&self) -> Vec<Id> {
        match self {
            Self::Chord(chord) => std::iter::once(chord.id)
                .chain(chord.notes.iter().map(|note| note.id))
                .chain(chord.graces.iter().flat_map(|grace| {
                    std::iter::once(grace.id).chain(grace.notes.iter().map(|note| note.id))
                }))
                .collect(),
            Self::Rest(rest) => vec![rest.id],
        }
    }
}

/// A monophonic stream of events within a measure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// Voice number as written in the source, used to keep stem directions and
    /// vertical offsets stable across measures.
    pub number: u8,
    /// Events in performance order; the model does not store absolute onsets
    /// because every edit would have to renumber them.
    #[serde(default)]
    pub events: Vec<Event>,
}

impl Voice {
    pub fn new(number: u8) -> Self {
        Self {
            number,
            events: Vec::new(),
        }
    }

    /// Total length of the voice.
    pub fn length(&self, time: &TimeSignature) -> Beats {
        self.events
            .iter()
            .map(|event| event.whole_notes(time))
            .sum()
    }

    /// The index of the chord that the chord at `index` alternates with,
    /// when it opens a well-formed two-chord tremolo: its tremolo has
    /// `alternates_with_next`, the event at `index + 1` is a chord, and both
    /// durations are equal and written under [`TREMOLO_PAIR_RATIO`]. Pairs
    /// form left to right, so a chord already taken as the second of the pair
    /// before it opens none of its own.
    pub fn tremolo_partner(&self, index: usize) -> Option<usize> {
        if index > 0 && self.tremolo_partner(index - 1) == Some(index) {
            return None;
        }
        let Some(Event::Chord(first)) = self.events.get(index) else {
            return None;
        };
        if !first.tremolo?.alternates_with_next {
            return None;
        }
        let Some(Event::Chord(second)) = self.events.get(index + 1) else {
            return None;
        };
        let duration = first.duration;
        if duration.tuplet() != Some(TREMOLO_PAIR_RATIO) || second.duration != duration {
            return None;
        }
        Some(index + 1)
    }

    /// The two indices of the well-formed pair holding the event at `index`,
    /// whether it is the first or the second chord.
    ///
    pub fn tremolo_pair_of(&self, index: usize) -> Option<(usize, usize)> {
        if let Some(previous) = index.checked_sub(1)
            && self.tremolo_partner(previous) == Some(index)
        {
            return Some((previous, index));
        }
        self.tremolo_partner(index).map(|partner| (index, partner))
    }
}

/// Attributes that take effect at the start of a measure.
///
/// Each is `None` when the measure inherits the previous one's value, which is
/// also what decides whether the engraver reprints the symbol.
///
/// Deliberately not `Copy`: a key signature and a metre both have shapes that
/// carry a list, and an attribute set that can be copied by accident is one
/// that stops being copyable the moment either grows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MeasureAttributes {
    #[serde(default)]
    pub clef: Option<Clef>,
    #[serde(default)]
    pub key: Option<Key>,
    #[serde(default)]
    pub time: Option<TimeSignature>,
    /// The key signature is not drawn in this measure, whether it states one
    /// or inherits one. The key still applies: pitches are unchanged.
    #[serde(default)]
    pub key_hidden: bool,
    /// The metre is not drawn in this measure; it still sets the bar's length.
    #[serde(default)]
    pub time_hidden: bool,
    /// What plays the part from this measure on, where that is not what played
    /// before. Every staff of the part states the same. The first measure states
    /// none: what plays there is the part's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<InstrumentSwitch>,
}

/// A change of the instrument playing a part, stated by a measure.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstrumentSwitch {
    /// `None`: not stated. The part's name tells, read with `transpose`, see
    /// [`Score::instrument_at`].
    #[serde(default)]
    pub instrument: Option<Instrument>,
    /// From written to sounding; `None` at concert pitch, not "as before".
    #[serde(default)]
    pub transpose: Option<Transpose>,
    /// Beside the systems that start under it; `None`: the part's own short
    /// name. Empty: none.
    #[serde(default)]
    pub short: Option<String>,
}

/// What the layout is told about the start of a measure, by the file the score
/// was read from or by an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Break {
    System,
    Page,
    /// No system starts here: the bar stays on the system of the bar before.
    Never,
}

/// How one staff prints one bar in place of its notes. The notes are kept, and
/// still played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BarStyle {
    /// A stemless slash on each beat in place of the first voice.
    Slashes,
    /// The first voice's rhythm, printed with slash heads.
    Rhythm,
}

/// One measure of one staff.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Measure {
    #[serde(default)]
    pub id: Id,
    /// The number printed above the measure; not necessarily its index.
    pub number: u32,
    pub attributes: MeasureAttributes,
    #[serde(default)]
    pub voices: Vec<Voice>,
    /// Drawn at the measure's left edge. Only a repeat opening asks for one;
    /// every other measure simply abuts the one before it.
    #[serde(default)]
    pub left_barline: Option<Barline>,
    #[serde(default)]
    pub right_barline: Barline,
    /// Numbers of the endings opening above this measure, in the order the
    /// source gives them: `1, 2` for a bar taken both the first and second
    /// time.
    #[serde(default)]
    pub ending_start: Option<Vec<u8>>,
    /// How an ending closing above this measure ends.
    #[serde(default)]
    pub ending_stop: Option<EndingStop>,
    /// How many measures of rest this one stands for, where the source says so
    /// rather than writing them out.
    ///
    /// Declared on the first measure of the run. An exporter that states this
    /// often leaves the measures it covers empty rather than filling them with
    /// rests, which is why it has to be read: an empty measure is not silence,
    /// it is nothing, and nothing is not something to gather.
    #[serde(default)]
    pub multiple_rest: Option<u32>,
    /// How many times a section closing here is played, where the source says.
    ///
    /// A repeat is played twice unless told otherwise, so this is written down
    /// only where a source states it — and it is stated as the source states
    /// it, including the twice that needs no printing.
    #[serde(default)]
    pub repeat_times: Option<u8>,
    /// Whether the source file hid this staff in this measure, as a notation
    /// program's "hide empty staves" writes it. A request, not an order: the
    /// engraver leaves the staff out of a system only when every measure the
    /// system holds carries it and the staff is empty there
    /// (see `otofu_engrave::HideEmptyStaves`).
    #[serde(default)]
    pub hidden_in_source: bool,
    /// The break before this measure in the score, on every staff of every
    /// part (see `otofu_engrave::SystemBreaks`). Importers leave the score's
    /// first measure without one, since a system always starts on it.
    #[serde(default)]
    pub system_break: Option<Break>,
    /// The break before this measure in its part's own view, on every staff of
    /// that part. Kept apart from [`system_break`](Self::system_break) because
    /// a part holds more bars to a line than the score does.
    #[serde(default)]
    pub part_break: Option<Break>,
    /// The staff size the page this measure starts, and the pages after it, are
    /// drawn at, as a ratio to the document's staff space in hundredths of a
    /// percent (10000 is the document's own size, 9259 is 100/108). Set where
    /// the source changed the size, on every staff of every part; `None` keeps
    /// the size of the page before. The engraver follows it only where it
    /// follows the score's breaks (`otofu_engrave::SystemBreaks::Written`),
    /// and a measure carrying one then starts a page.
    #[serde(default)]
    pub staff_size: Option<u16>,
    /// A clef written after the measure's last event that no later measure of
    /// the staff opens with, so only a staff's last measure carries one. The
    /// engraver draws it at change size before the final barline.
    #[serde(default)]
    pub closing_clef: Option<Clef>,
    /// On the measure and not in [`attributes`](Self::attributes), which later
    /// measures inherit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<BarStyle>,
}

impl Measure {
    pub fn new(number: u32) -> Self {
        Self {
            number,
            ..Self::default()
        }
    }

    /// The staff size that starts a page here. A [`staff_size`](Self::staff_size)
    /// outside 1000..=40000 (10-400 %) can only come from a hand-edited file and
    /// is ignored.
    pub fn page_size(&self) -> Option<u16> {
        self.staff_size.filter(|size| (1000..=40000).contains(size))
    }

    /// Every clef change inside the measure, by onset, ascending.
    ///
    /// Two voices changing at one onset is a source contradicting itself; the
    /// first voice in `voices` order is kept, so the engraver and the editor
    /// read the same clef from the same measure.
    pub fn clef_changes(&self, time: &TimeSignature) -> Vec<(Beats, Clef)> {
        let mut changes = Vec::new();
        for voice in &self.voices {
            let mut onset = Beats::from_integer(0);
            for event in &voice.events {
                if let Some(clef) = event.clef_change() {
                    changes.push((onset, clef));
                }
                onset += event.whole_notes(time);
            }
        }
        // Stable, so the first voice's entry stays first at a tie.
        changes.sort_by_key(|(onset, _)| *onset);
        changes.dedup_by_key(|(onset, _)| *onset);
        changes
    }

    /// The longest voice, which is what the measure's width must accommodate.
    pub fn length(&self, time: &TimeSignature) -> Beats {
        self.voices
            .iter()
            .map(|voice| voice.length(time))
            .max()
            .unwrap_or_default()
    }
}

/// A staff belonging to a part, holding that part's measures.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Staff {
    /// A staff line, a clef and a key signature are drawn against the staff
    /// rather than against anything in it, so a click on one has nothing else
    /// to name.
    #[serde(default)]
    pub id: Id,
    #[serde(default)]
    pub measures: Vec<Measure>,
}

impl Staff {
    /// A staff holding these measures, with no id until a score adopts it.
    pub fn new(measures: Vec<Measure>) -> Self {
        Self {
            id: Id::UNASSIGNED,
            measures,
        }
    }

    /// The clef each measure opens in.
    pub fn opening_clefs(&self) -> Vec<Clef> {
        self.clefs_in_force().map(|(opening, _)| opening).collect()
    }

    /// Whether each measure is one of drums, opening in a percussion clef. A
    /// part that changes to drums and back does so at barlines, so a staff can
    /// be of drums in some measures and not in others.
    pub fn drum_bars(&self) -> Vec<bool> {
        if !self.names_percussion() {
            return vec![false; self.measures.len()];
        }
        self.clefs_in_force()
            .map(|(opening, _)| opening.is_percussion())
            .collect()
    }

    /// Whether drums are read anywhere in each measure, which a file may take
    /// up or leave inside one.
    pub fn bars_reading_drums(&self) -> Vec<bool> {
        if !self.names_percussion() {
            return vec![false; self.measures.len()];
        }
        self.clefs_in_force()
            .map(|(opening, changes)| {
                opening.is_percussion() || changes.iter().any(|&(_, clef)| clef.is_percussion())
            })
            .collect()
    }

    /// Whether the staff is of drums in some places and pitched in others.
    pub fn turns_drums(&self) -> bool {
        if !self.names_percussion() {
            return false;
        }
        let kinds: Vec<bool> = self
            .clefs_in_force()
            .flat_map(|(opening, changes)| {
                let changes = changes.into_iter().map(|(_, clef)| clef);
                std::iter::once(opening).chain(changes)
            })
            .map(Clef::is_percussion)
            .collect();
        kinds.contains(&true) && kinds.contains(&false)
    }

    /// The ids of the notes that are drums: those read in a percussion clef
    /// where they stand, which a file may change inside a measure.
    pub fn drum_notes(&self) -> HashSet<Id> {
        let mut drums = HashSet::new();
        if !self.names_percussion() {
            return drums;
        }
        let mut time = TimeSignature::new(4, 4);
        for (measure, (opening, changes)) in self.measures.iter().zip(self.clefs_in_force()) {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            for voice in &measure.voices {
                let mut onset = Beats::from_integer(0);
                for event in &voice.events {
                    let change = changes.iter().rev().find(|&&(at, _)| at <= onset);
                    if change.map_or(opening, |&(_, clef)| clef).is_percussion()
                        && let Event::Chord(chord) = event
                    {
                        let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
                        drums.extend(graces.chain(&chord.notes).map(|note| note.id));
                    }
                    onset += event.whole_notes(&time);
                }
            }
        }
        drums
    }

    /// Whether a percussion clef stands anywhere on the staff. Nearly no staff
    /// names one, and what asks for drums asks it of every staff of a score.
    fn names_percussion(&self) -> bool {
        let drum = |clef: Option<Clef>| clef.is_some_and(Clef::is_percussion);
        self.measures.iter().any(|measure| {
            drum(measure.attributes.clef)
                || measure
                    .voices
                    .iter()
                    .flat_map(|voice| &voice.events)
                    .any(|event| drum(event.clef_change()))
        })
    }

    /// The clef each measure opens in, with the changes inside it. A closing
    /// clef with a measure after it is passed over, as the engraver does.
    fn clefs_in_force(&self) -> impl Iterator<Item = (Clef, Vec<(Beats, Clef)>)> {
        let mut running = Clef::TREBLE;
        let mut time = TimeSignature::new(4, 4);
        self.measures.iter().map(move |measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            let changes = measure.clef_changes(&time);
            let opening = match changes.first() {
                Some(&(onset, clef)) if onset == Beats::from_integer(0) => clef,
                _ => measure.attributes.clef.unwrap_or(running),
            };
            running = changes.last().map_or(opening, |&(_, clef)| clef);
            (opening, changes)
        })
    }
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grace {
    /// A group of graces is one thing to a reader: one stem, one flag, one
    /// beam across them, and one value for all of them. Naming it is what lets
    /// a click on any of it reach the group rather than only the note under
    /// the pointer.
    #[serde(default)]
    pub id: Id,
    pub notes: Vec<Note>,
    /// Decides the flag or the beam. Not a [`Duration`]: a grace note takes no
    /// dots, joins no tuplet, and occupies no time to be asked for.
    pub value: NoteValue,
    /// The stroke through the stem of an acciaccatura.
    #[serde(default)]
    pub slash: bool,
    /// How many staves below the staff its chord is drawn on this grace is
    /// drawn on (negative: above), within the same part: a grace written on
    /// the other hand's staff of a keyboard part, leading into a note on
    /// this one. Zero for nearly every grace, which is drawn with its chord
    /// wherever the chord's own [`Chord::staff_shift`] puts it. A shift that
    /// leaves the part is drawn as zero.
    #[serde(default)]
    pub staff_shift: i8,
}

impl Grace {
    pub fn single(pitch: Pitch, value: NoteValue) -> Self {
        Self {
            id: Id::UNASSIGNED,
            notes: vec![Note::new(pitch)],
            value,
            slash: false,
            staff_shift: 0,
        }
    }
}

/// How far a part's written pitch sits from what it sounds.
///
/// Both numbers are needed, and neither implies the other: the chromatic
/// distance is what sounds, the diatonic distance is how many staff steps the
/// spelling moves. A B flat clarinet is `chromatic: -2, diatonic: -1` — a
/// written C sounds a B flat, not an A sharp — and a written F sharp sounds an
/// E, which no semitone count alone would spell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Transpose {
    /// Semitones from written to sounding.
    pub chromatic: i8,
    /// Staff steps from written to sounding, which fixes the spelling.
    pub diatonic: i8,
    /// Whole octaves on top of the two above.
    #[serde(default)]
    pub octave_change: i8,
}

impl Transpose {
    /// What `written` sounds at in a bar that transposes `by`, in quarter
    /// tones from MIDI key 0.
    ///
    /// Answers a count rather than a spelled pitch: a sounding pitch has
    /// no spelling of its own, and inventing one would be the model deciding
    /// how a reader of the concert score should write it.
    pub fn sounding_quarters(by: Option<Self>, written: Pitch) -> i32 {
        match by {
            Some(by) => {
                let semitones = i32::from(by.chromatic) + 12 * i32::from(by.octave_change);
                written.quarters() + 2 * semitones
            }
            None => written.quarters(),
        }
    }

    /// What a written note has to move by to keep its sound when it goes from
    /// a part transposing by `from` to one transposing by `to`: a flute line
    /// given to a B flat clarinet moves up a tone. `None` where nothing moves.
    ///
    /// The octave change is folded into the other two, so that two ways of
    /// writing one transposition are the same here.
    pub fn between(from: Option<Self>, to: Option<Self>) -> Option<Self> {
        let total = |of: Option<Self>| {
            let of = of.unwrap_or_default();
            (
                i32::from(of.chromatic) + 12 * i32::from(of.octave_change),
                i32::from(of.diatonic) + 7 * i32::from(of.octave_change),
            )
        };
        let ((chromatic, diatonic), (to_chromatic, to_diatonic)) = (total(from), total(to));
        // A transposition is a few dozen semitones; the clamp only keeps
        // nonsense read from a file from overflowing.
        let fit = |value: i32| value.clamp(i8::MIN.into(), i8::MAX.into()) as i8;
        let by = Self {
            chromatic: fit(chromatic - to_chromatic),
            diatonic: fit(diatonic - to_diatonic),
            octave_change: 0,
        };
        (by != Self::default()).then_some(by)
    }

    /// The key a part transposing so writes where it sounds in `concert`. The
    /// signs of a custom signature move with the notes they alter; where one
    /// would pass a double sharp or flat, the signature comes back as it is.
    pub fn written_key(self, concert: &Key) -> Key {
        self.moved_key(concert, -1)
    }

    /// The key that sounds where a part transposing so writes `written`. A key
    /// that [`Transpose::written_key`] wrapped comes back as its enharmonic
    /// twin.
    pub fn concert_key(self, written: &Key) -> Key {
        self.moved_key(written, 1)
    }

    fn moved_key(self, key: &Key, direction: i32) -> Key {
        let fifths = match key {
            Key::Fifths(fifths) => fifths,
            Key::Custom(signs) => return self.moved_signs(key, signs, direction),
        };
        // A semitone is seven steps round the circle of fifths. Folded to
        // -5..=6, so that a sharp key wins over its flat mirror.
        let turn = (i32::from(self.chromatic) * 7).rem_euclid(12);
        let shift = if turn > 6 { turn - 12 } else { turn };
        let moved = i32::from(*fifths) + direction * shift;
        // Seven sharps or flats are written signatures, so only what passes
        // them wraps; clamping would give the wrong number of accidentals.
        let wrapped = if moved > 7 {
            moved - 12
        } else if moved < -7 {
            moved + 12
        } else {
            moved
        };
        Key::Fifths(wrapped as i8)
    }

    /// The custom signature `key`, drawn as `signs`, after each of its seven
    /// notes has moved by the interval: the flats first, then the sharps.
    fn moved_signs(self, key: &Key, signs: &[(Step, Accidental)], direction: i32) -> Key {
        let steps = direction * i32::from(self.diatonic);
        let semitones = direction * i32::from(self.chromatic);
        // Octaves leave the signature as it was, order and all.
        if steps % 7 == 0 && semitones % 12 == 0 {
            return key.clone();
        }
        let mut moved: [Option<Accidental>; 7] = [None; 7];
        for from in FLAT_ORDER {
            let position = from.diatonic_index() + steps;
            let to = Step::from_diatonic_index(position);
            let octave = position.div_euclid(7).clamp(i8::MIN.into(), i8::MAX.into()) as i8;
            let held = key.alteration_quarters(from);
            let quarters = Pitch::new(from, 0, 0).quarters() + i32::from(held) + 2 * semitones
                - Pitch::new(to, 0, octave).quarters();
            if quarters == 0 {
                continue;
            }
            let own = signs.iter().find(|&&(step, _)| step == from);
            let form = match own {
                Some((_, sign)) if sign.is_arrowed() => QuarterForm::Arrows,
                _ => QuarterForm::Stein,
            };
            // A sign that alters its note as much as before keeps its shape.
            let sign = own
                .map(|&(_, sign)| sign)
                .filter(|sign| i32::from(sign.quarters()) == quarters)
                .or_else(|| Accidental::of_quarters(i8::try_from(quarters).ok()?, form));
            let Some(sign) = sign else {
                return key.clone();
            };
            moved[to.diatonic_index() as usize] = Some(sign);
        }
        let at = |step: Step| moved[step.diatonic_index() as usize].map(|sign| (step, sign));
        let flats = FLAT_ORDER.into_iter().filter_map(at);
        let sharps = SHARP_ORDER.into_iter().filter_map(at);
        let written = Key::Custom(
            flats
                .filter(|(_, sign)| sign.quarters() < 0)
                .chain(sharps.filter(|(_, sign)| sign.quarters() > 0))
                .collect(),
        );
        written.usual().unwrap_or(written)
    }
}

/// One instrument or performer's music.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Part {
    #[serde(default)]
    pub id: Id,
    /// Identifier from the source file, kept so that later passes can refer
    /// back to it. Not this part's identity within the score, which is `id`.
    pub source_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub abbreviation: Option<String>,
    /// The name as printed, where the source prints it differently from
    /// `name`: lines are split at '\n', and ♭ ♯ ♮ 𝄪 𝄫 are drawn as music
    /// glyphs. `name` keeps the plain text for lists and the editor.
    #[serde(default)]
    pub name_display: Option<String>,
    /// The same for `abbreviation`.
    #[serde(default)]
    pub abbreviation_display: Option<String>,
    /// Whether `name` is drawn beside the first system. A source may name a
    /// part without printing the name; the text is kept for the editor and the
    /// part list.
    #[serde(default = "printed")]
    pub print_name: bool,
    /// Whether `abbreviation` is drawn beside the systems after the first.
    #[serde(default = "printed")]
    pub print_abbreviation: bool,
    /// One entry per staff; a piano part has two.
    #[serde(default)]
    pub staves: Vec<Staff>,
    /// Ties and slurs running between this part's events, in no meaningful
    /// order. On the part rather than on a staff, because a curve crosses
    /// staves and never crosses parts.
    #[serde(default)]
    pub spanners: Vec<Spanner>,
    /// From written to sounding; `None` for an instrument at concert pitch.
    ///
    /// The model holds the written pitch, which is what an engraver reads and
    /// what an editor types, so this is never applied on the way in or out —
    /// it is asked for when something needs to know what the part sounds.
    #[serde(default)]
    pub transpose: Option<Transpose>,
    /// What plays the part, where the source or the user said so. `None`: its
    /// name tells, see [`Score::instrument_of`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument: Option<Instrument>,
}

fn printed() -> bool {
    true
}

// Not derived: a part prints its names unless told otherwise, and a derived
// `false` would silently hide them from every `..Part::default()`.
impl Default for Part {
    fn default() -> Self {
        Self {
            id: Id::default(),
            source_id: String::new(),
            name: None,
            abbreviation: None,
            name_display: None,
            abbreviation_display: None,
            print_name: true,
            print_abbreviation: true,
            staves: Vec::new(),
            spanners: Vec::new(),
            transpose: None,
            instrument: None,
        }
    }
}

impl Part {
    /// Which of the two names is drawn, as the `nth` beside the id: the full
    /// one beside the first system, the short one after it.
    pub const NAME: u16 = 0;
    pub const ABBREVIATION: u16 = 1;

    /// The switches, with the measure that states each. Every staff states the
    /// same, so the first is read.
    fn stated_switches(&self) -> impl Iterator<Item = (usize, &InstrumentSwitch)> {
        self.staves
            .first()
            .into_iter()
            .flat_map(|staff| &staff.measures)
            .enumerate()
            .filter_map(|(at, measure)| Some((at, measure.attributes.switch.as_ref()?)))
    }

    /// The switch in force in a measure, `None` where the part plays its own.
    /// A measure past the end is as the last.
    pub fn switch_at(&self, measure: usize) -> Option<&InstrumentSwitch> {
        self.stated_switches()
            .take_while(|&(at, _)| at <= measure)
            .last()
            .map(|(_, switch)| switch)
    }

    /// From written to sounding in a measure.
    pub fn transpose_at(&self, measure: usize) -> Option<Transpose> {
        self.switch_at(measure)
            .map_or(self.transpose, |switch| switch.transpose)
    }

    /// [`Part::transpose_at`] for each measure, so that a loop over notes does
    /// not walk the part again for every one.
    pub fn transposes(&self) -> Vec<Option<Transpose>> {
        let mut all = Vec::with_capacity(self.measure_count());
        for (measures, switch) in self.stretches() {
            let transpose = switch.map_or(self.transpose, |switch| switch.transpose);
            all.resize(measures.end, transpose);
        }
        all
    }

    /// The runs of measures under one switch, in order, the first the part's own.
    pub fn stretches(&self) -> Vec<(Range<usize>, Option<&InstrumentSwitch>)> {
        let end = self.measure_count();
        let mut stretches = vec![(0..end, None)];
        for (at, switch) in self.stated_switches() {
            if let Some((before, _)) = stretches.last_mut() {
                before.end = at;
            }
            stretches.push((at..end, Some(switch)));
        }
        stretches
    }

    /// Whether the part has words to sing.
    pub fn sung(&self) -> bool {
        self.staves
            .iter()
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
    }

    /// Whether another instrument takes the part anywhere.
    pub fn switches(&self) -> bool {
        self.stated_switches().next().is_some()
    }

    /// Every id the part and what it holds answer to, in the order it is
    /// walked, what is still unassigned among them.
    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        std::iter::once(self.id)
            .chain(self.spanners.iter().map(|spanner| spanner.id))
            .chain(self.staves.iter().flat_map(|staff| {
                std::iter::once(staff.id).chain(staff.measures.iter().flat_map(|measure| {
                    std::iter::once(measure.id).chain(
                        measure
                            .voices
                            .iter()
                            .flat_map(|voice| voice.events.iter().flat_map(Event::ids)),
                    )
                }))
            }))
    }

    pub fn measure_count(&self) -> usize {
        self.staves
            .iter()
            .map(|staff| staff.measures.len())
            .max()
            .unwrap_or(0)
    }

    /// Every spanner as the music it connects, rather than as the ids it names.
    ///
    /// Equality across the model asks whether two things are the same music,
    /// and a spanner is the one place an id sits *inside* the music. Two parts
    /// holding the same slur were handed different ids for its ends, so the
    /// ends have to be resolved to where they sit before they can be compared.
    /// See [`Id`].
    fn spanning(&self) -> Vec<Spanning> {
        let places = self.places();
        let mut spanning: Vec<_> = self
            .spanners
            .iter()
            .map(|spanner| {
                (
                    spanner.kind,
                    spanner.placement,
                    places.get(&spanner.from).cloned(),
                    places.get(&spanner.to).cloned(),
                )
            })
            .collect();
        // Order is not part of the music: two parts may have gathered the same
        // curves in either order.
        spanning.sort_by(|one, other| (&one.2, &one.3, one.0).cmp(&(&other.2, &other.3, other.0)));
        spanning
    }

    /// Where each identified thing in this part sits, as a path of indices.
    ///
    /// Anything still unassigned is left out, so that the many things sharing
    /// [`Id::UNASSIGNED`] do not all answer to it.
    fn places(&self) -> HashMap<Id, Path> {
        let mut places = HashMap::new();
        let mut put = |id: Id, path: Path| {
            if id.is_assigned() {
                places.insert(id, path);
            }
        };
        for (staff_index, staff) in self.staves.iter().enumerate() {
            for (measure_index, measure) in staff.measures.iter().enumerate() {
                for (voice_index, voice) in measure.voices.iter().enumerate() {
                    for (event_index, event) in voice.events.iter().enumerate() {
                        let at = vec![staff_index, measure_index, voice_index, event_index];
                        match event {
                            Event::Chord(chord) => {
                                put(chord.id, at.clone());
                                for (index, note) in chord.notes.iter().enumerate() {
                                    put(note.id, [at.as_slice(), &[index]].concat());
                                }
                                for (grace_index, grace) in chord.graces.iter().enumerate() {
                                    for (index, note) in grace.notes.iter().enumerate() {
                                        put(
                                            note.id,
                                            [at.as_slice(), &[grace_index, index]].concat(),
                                        );
                                    }
                                }
                            }
                            Event::Rest(rest) => put(rest.id, at),
                        }
                    }
                }
            }
        }
        places
    }
}

/// Where something sits inside a part: staff, measure, voice, event, and
/// whatever is needed below that.
type Path = Vec<usize>;

/// One spanner as the music it connects: what it draws, which side it takes,
/// and where each of its ends sits. See [`Part::spanning`].
type Spanning = (SpannerKind, Option<Placement>, Option<Path>, Option<Path>);

/// The symbol drawn down the left of a run of staves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Eq, Default, Serialize, Deserialize)]
pub struct PartGroup {
    /// A brace, a bracket and a group name are the group's own marks, and a
    /// group is named by nothing else in the score.
    #[serde(default)]
    pub id: Id,
    /// Index of the first part, and one past the last.
    pub first: usize,
    pub end: usize,
    #[serde(default)]
    pub symbol: GroupSymbol,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub abbreviation: Option<String>,
    /// Whether barlines run from the group's first staff to its last.
    #[serde(default)]
    pub barline: bool,
}

impl PartGroup {
    /// Which of the two names is drawn, as the `nth` beside the id: the full
    /// one beside the first system, the short one after it.
    pub const NAME: u16 = 0;
    pub const ABBREVIATION: u16 = 1;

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
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScoreInfo {
    /// The title block is drawn as marks like anything else and a user will
    /// click it, so it answers to an id even though it is a field of the score
    /// rather than a thing standing in one.
    #[serde(default)]
    pub id: Id,
    #[serde(default)]
    pub title: Option<String>,
    /// A second line under the title: a movement, or what the piece is a
    /// setting of.
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub composer: Option<String>,
    #[serde(default)]
    pub arranger: Option<String>,
    #[serde(default)]
    pub lyricist: Option<String>,
    /// The rights line, which belongs at the foot of the first page rather
    /// than with the other credits.
    #[serde(default)]
    pub copyright: Option<String>,
}

impl ScoreInfo {
    /// Which credit a mark drawn from the title block is, as the `nth` beside
    /// the block's id.
    ///
    /// One id names all six, so the number is what tells a click on the title
    /// from a click on the composer. It follows the order of the fields rather
    /// than the order they are drawn in, so that moving a credit on the page
    /// does not rename it.
    pub const TITLE: u16 = 0;
    pub const SUBTITLE: u16 = 1;
    pub const COMPOSER: u16 = 2;
    pub const ARRANGER: u16 = 3;
    pub const LYRICIST: u16 = 4;
    pub const COPYRIGHT: u16 = 5;
}

/// Equality across the model asks whether two things are the same music, so an
/// id — and the counter that hands them out — takes no part in it. See [`Id`].
macro_rules! eq_ignoring_id {
    ($type:ty, |$one:ident, $other:ident| $body:expr) => {
        impl PartialEq for $type {
            fn eq(&self, other: &Self) -> bool {
                let ($one, $other) = (self, other);
                $body
            }
        }
    };
}

eq_ignoring_id!(Note, |a, b| a.placement == b.placement
    && a.head == b.head
    && a.filled == b.filled
    && a.accidental == b.accidental
    && a.visible == b.visible
    && a.fingering == b.fingering
    && a.accidental_parentheses == b.accidental_parentheses);

eq_ignoring_id!(Chord, |a, b| a.duration == b.duration
    && a.notes == b.notes
    && a.stem == b.stem
    && a.beams == b.beams
    && a.flat_beam == b.flat_beam
    && a.tuplet_start == b.tuplet_start
    && a.tuplet_stop == b.tuplet_stop
    && a.tuplet_style == b.tuplet_style
    && a.articulations == b.articulations
    && a.directions == b.directions
    && a.clef_change == b.clef_change
    && a.fermata == b.fermata
    && a.arpeggio == b.arpeggio
    && a.tremolo == b.tremolo
    && a.ornament == b.ornament
    && a.lyrics == b.lyrics
    && a.graces == b.graces
    && a.spaced_when_hidden == b.spaced_when_hidden
    && a.staff_shift == b.staff_shift
    && a.cue == b.cue
    && a.cue_sounds == b.cue_sounds);

eq_ignoring_id!(Grace, |a, b| a.notes == b.notes
    && a.value == b.value
    && a.slash == b.slash
    && a.staff_shift == b.staff_shift);

eq_ignoring_id!(Rest, |a, b| a.duration == b.duration
    && a.visible == b.visible
    && a.spaced_when_hidden == b.spaced_when_hidden
    && a.tuplet_start == b.tuplet_start
    && a.tuplet_stop == b.tuplet_stop
    && a.tuplet_style == b.tuplet_style
    && a.directions == b.directions
    && a.clef_change == b.clef_change
    && a.fermata == b.fermata
    && a.cue == b.cue
    && a.position == b.position);

eq_ignoring_id!(Measure, |a, b| a.number == b.number
    && a.attributes == b.attributes
    && a.voices == b.voices
    && a.left_barline == b.left_barline
    && a.right_barline == b.right_barline
    && a.ending_start == b.ending_start
    && a.ending_stop == b.ending_stop
    && a.multiple_rest == b.multiple_rest
    && a.repeat_times == b.repeat_times
    && a.hidden_in_source == b.hidden_in_source
    && a.system_break == b.system_break
    && a.part_break == b.part_break
    && a.staff_size == b.staff_size
    && a.closing_clef == b.closing_clef
    && a.style == b.style);

eq_ignoring_id!(Staff, |a, b| a.measures == b.measures);

eq_ignoring_id!(PartGroup, |a, b| a.first == b.first
    && a.end == b.end
    && a.symbol == b.symbol
    && a.name == b.name
    && a.abbreviation == b.abbreviation
    && a.barline == b.barline);

eq_ignoring_id!(ScoreInfo, |a, b| a.title == b.title
    && a.subtitle == b.subtitle
    && a.composer == b.composer
    && a.arranger == b.arranger
    && a.lyricist == b.lyricist
    && a.copyright == b.copyright);

eq_ignoring_id!(Part, |a, b| a.source_id == b.source_id
    && a.name == b.name
    && a.abbreviation == b.abbreviation
    && a.name_display == b.name_display
    && a.abbreviation_display == b.abbreviation_display
    && a.print_name == b.print_name
    && a.print_abbreviation == b.print_abbreviation
    && a.staves == b.staves
    && a.transpose == b.transpose
    && a.instrument == b.instrument
    && a.spanning() == b.spanning());

eq_ignoring_id!(Score, |a, b| a.info == b.info
    && a.parts == b.parts
    && a.groups == b.groups);

#[cfg(test)]
mod typed_key_tests {
    use super::*;

    #[test]
    fn signs_are_read_in_the_order_typed() {
        let typed = Key::Custom(vec![
            (Step::B, Accidental::Flat),
            (Step::F, Accidental::Sharp),
        ]);
        assert_eq!(Key::read("Bb F#"), Some(typed.clone()));
        assert_eq!(Key::read("bbf#"), Some(typed.clone()));
        assert_eq!(typed.signs().as_deref(), Some("Bb F#"));
        assert_eq!(Key::read("F#"), Some(Key::Fifths(1)));
        assert_eq!(Key::read("F# Fb"), None);
        assert_eq!(Key::read("H#"), None);
    }
}

#[cfg(test)]
mod transposed_key_tests {
    use super::*;

    /// A B flat instrument, such as a clarinet.
    const CLARINET: Transpose = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };

    #[test]
    fn a_clarinet_reads_two_sharps_more() {
        for fifths in -7..=5 {
            let concert = Key::Fifths(fifths);
            let written = Key::Fifths(fifths + 2);
            assert_eq!(CLARINET.written_key(&concert), written);
            assert_eq!(CLARINET.concert_key(&written), concert);
        }
    }

    #[test]
    fn a_clarinet_reads_the_signs_of_a_custom_key_a_tone_up() {
        let custom = |signs: [(Step, Accidental); 2]| Key::Custom(signs.to_vec());
        let concert = custom([(Step::B, Accidental::Flat), (Step::F, Accidental::Sharp)]);
        let written = custom([(Step::F, Accidental::Sharp), (Step::G, Accidental::Sharp)]);
        assert_eq!(CLARINET.written_key(&concert), written);
        assert_eq!(CLARINET.concert_key(&written), concert);
    }

    #[test]
    fn a_key_past_seven_wraps() {
        // Eight sharps are written as four flats, and eight flats as four
        // sharps.
        assert_eq!(CLARINET.written_key(&Key::Fifths(6)), Key::Fifths(-4));
        assert_eq!(CLARINET.concert_key(&Key::Fifths(-6)), Key::Fifths(4));
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::duration::NoteValue;
    use crate::pitch::Step;

    #[test]
    fn a_closing_clef_does_not_turn_the_next_bar_to_drums() {
        // As the engraver reads it: a closing clef with a bar after it says
        // nothing of that bar.
        let mut first = Measure::new(1);
        first.closing_clef = Some(Clef::PERCUSSION);
        let mut last = Measure::new(3);
        last.attributes.clef = Some(Clef::PERCUSSION);
        let staff = Staff::new(vec![first, Measure::new(2), last]);
        assert_eq!(staff.drum_bars(), [false, false, true]);
        assert!(staff.turns_drums());
    }

    #[test]
    fn equality_sees_a_staff_shift_a_closing_clef_and_whether_names_print() {
        let chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        let shifted = Chord {
            staff_shift: 1,
            ..chord.clone()
        };
        assert_ne!(chord, shifted);

        let measure = Measure::new(1);
        let closing = Measure {
            closing_clef: Some(Clef::BASS),
            ..measure.clone()
        };
        assert_ne!(measure, closing);

        let sized = Measure {
            staff_size: Some(9259),
            ..measure.clone()
        };
        assert_ne!(measure, sized);

        let part = Part::default();
        assert_ne!(
            part,
            Part {
                print_name: false,
                ..part.clone()
            }
        );
        assert_ne!(
            part,
            Part {
                print_abbreviation: false,
                ..part.clone()
            }
        );
    }

    fn sung(step: Step) -> Event {
        Event::Chord(Chord::single(
            Pitch::new(step, 0, 4),
            Duration::new(NoteValue::Quarter),
        ))
    }

    fn one_measure(steps: &[Step]) -> Score {
        let mut measure = Measure::new(1);
        let mut voice = Voice::new(1);
        for step in steps {
            voice.events.push(sung(*step));
        }
        measure.voices.push(voice);
        Score {
            parts: vec![Part {
                staves: vec![Staff::new(vec![measure])],
                ..Part::default()
            }],
            ..Score::default()
        }
    }

    fn ids(score: &Score) -> Vec<Id> {
        let mut seen = vec![score.info.id];
        for part in &score.parts {
            seen.push(part.id);
            for staff in &part.staves {
                seen.push(staff.id);
                for measure in &staff.measures {
                    seen.push(measure.id);
                    for voice in &measure.voices {
                        for event in &voice.events {
                            match event {
                                Event::Chord(chord) => {
                                    seen.push(chord.id);
                                    seen.extend(chord.notes.iter().map(|note| note.id));
                                }
                                Event::Rest(rest) => seen.push(rest.id),
                            }
                        }
                    }
                }
            }
        }
        seen.extend(score.groups.iter().map(|group| group.id));
        seen
    }

    #[test]
    fn part_alone_keeps_the_part_and_drops_the_groups() {
        let mut score = Score {
            parts: ["P1", "P2", "P3"]
                .map(|source_id| Part {
                    source_id: source_id.into(),
                    staves: vec![Staff::new(vec![Measure::new(1)])],
                    ..Part::default()
                })
                .into(),
            groups: vec![PartGroup {
                first: 0,
                end: 2,
                ..PartGroup::default()
            }],
            ..Score::default()
        };
        score.info.title = Some("Suite".into());
        score.assign_ids();

        let alone = score
            .part_alone(score.parts[1].id)
            .expect("the part is there");
        assert_eq!(alone.parts.len(), 1);
        assert_eq!(alone.parts[0], score.parts[1]);
        assert_eq!(alone.parts[0].id, score.parts[1].id);
        assert!(alone.groups.is_empty());
        assert_eq!(alone.info, score.info);
        assert_eq!(alone.info.id, score.info.id);
        assert_eq!(alone.next_id, score.next_id);

        assert!(score.part_alone(score.info.id).is_none());
    }

    #[test]
    fn a_part_named_by_its_players_takes_its_group_name() {
        let part = |name: &str| Part {
            name: Some(name.into()),
            ..Part::default()
        };
        let score = Score {
            parts: vec![part("Flute"), part("1 2"), part("3 4"), part("Tuba")],
            groups: vec![
                PartGroup {
                    first: 0,
                    end: 4,
                    name: Some("Winds".into()),
                    ..PartGroup::default()
                },
                PartGroup {
                    first: 1,
                    end: 3,
                    name: Some("Horns\nin F".into()),
                    ..PartGroup::default()
                },
            ],
            ..Score::default()
        };
        let shown = |index: usize| score.parts[index].name.clone().unwrap_or_default();
        assert_eq!(
            score.group_name_of(1, &shown(1)).as_deref(),
            Some("Horns in F")
        );
        assert_eq!(
            score.group_name_of(2, &shown(2)).as_deref(),
            Some("Horns in F")
        );
        assert_eq!(
            score.group_name_of(0, &shown(0)),
            None,
            "a family's name is not taken"
        );
        assert_eq!(score.group_name_of(3, &shown(3)), None);
        // The text shown decides, not the name: a display name with letters
        // stands on its own over numbers in the name.
        assert_eq!(score.group_name_of(1, "Horn 1"), None);
    }

    #[test]
    fn everything_built_without_an_id_is_given_one() {
        let mut score = one_measure(&[Step::C, Step::D]);
        assert!(ids(&score).iter().all(|id| !id.is_assigned()));

        score.assign_ids();
        let assigned = ids(&score);
        assert!(assigned.iter().all(|id| id.is_assigned()));

        let mut unique = assigned.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), assigned.len(), "an id was handed out twice");
    }

    #[test]
    fn an_id_survives_an_insertion_in_front_of_it() {
        let mut score = one_measure(&[Step::C, Step::D]);
        score.assign_ids();
        let second = match &score.parts[0].staves[0].measures[0].voices[0].events[1] {
            Event::Chord(chord) => chord.id,
            Event::Rest(rest) => rest.id,
        };

        // The position the note answered to is now another note's.
        score.parts[0].staves[0].measures[0].voices[0]
            .events
            .insert(0, sung(Step::E));
        score.assign_ids();
        let moved = match &score.parts[0].staves[0].measures[0].voices[0].events[2] {
            Event::Chord(chord) => chord.id,
            Event::Rest(rest) => rest.id,
        };
        assert_eq!(
            moved, second,
            "the note stopped being itself when one moved"
        );
    }

    #[test]
    fn the_counter_catches_up_with_ids_it_did_not_hand_out() {
        // A score assembled rather than built: everything already carries an
        // id, and the counter knows nothing about them.
        let mut assembled = one_measure(&[Step::C, Step::D]);
        assembled.assign_ids();
        let handed = ids(&assembled);
        assembled.next_id = 0;

        assembled.assign_ids();
        let fresh = assembled.mint();
        assert!(
            !handed.contains(&fresh),
            "an id something already answers to was handed out again"
        );
    }

    #[test]
    fn a_deleted_id_is_never_handed_out_again() {
        let mut score = one_measure(&[Step::C, Step::D]);
        score.assign_ids();
        let removed = ids(&score);

        score.parts[0].staves[0].measures[0].voices[0].events.pop();
        score.parts[0].staves[0].measures[0].voices[0]
            .events
            .push(sung(Step::E));
        score.assign_ids();

        let after = ids(&score);
        let fresh = after.last().copied().expect("the new note");
        assert!(
            !removed[..removed.len() - 2].contains(&fresh),
            "an id an undo record might still name was reused"
        );
    }

    #[test]
    fn the_same_music_compares_equal_whatever_ids_it_was_handed() {
        let plain = one_measure(&[Step::C, Step::D]);
        let mut identified = plain.clone();
        identified.assign_ids();
        assert_eq!(plain, identified);

        let mut twice = one_measure(&[Step::C, Step::D]);
        twice.assign_ids();
        twice.assign_ids();
        assert_eq!(identified, twice);
    }

    /// Ties the first note of a score to its second, and hands back the score.
    fn tied(mut score: Score) -> Score {
        score.assign_ids();
        let notes: Vec<Id> = score.parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Chord(chord) => Some(chord.notes[0].id),
                Event::Rest(_) => None,
            })
            .collect();
        score.parts[0]
            .spanners
            .push(Spanner::new(SpannerKind::Tie, notes[0], notes[1]));
        score.assign_ids();
        score
    }

    #[test]
    fn the_same_tie_compares_equal_whatever_ids_its_ends_were_handed() {
        let one = tied(one_measure(&[Step::C, Step::C]));

        // The same music, but every id is a different number: the score it is
        // built on has already handed out a hundred.
        let mut ahead = one_measure(&[Step::C, Step::C]);
        ahead.next_id = 100;
        let other = tied(ahead);

        assert_ne!(
            one.parts[0].spanners[0].from, other.parts[0].spanners[0].from,
            "the two ties name the same id, so this proves nothing"
        );
        assert_eq!(one, other);
    }

    #[test]
    fn a_tie_between_other_notes_is_other_music() {
        let one = tied(one_measure(&[Step::C, Step::C, Step::C]));

        let mut other = one.clone();
        let last = match &other.parts[0].staves[0].measures[0].voices[0].events[2] {
            Event::Chord(chord) => chord.notes[0].id,
            Event::Rest(_) => unreachable!("a note is a chord"),
        };
        other.parts[0].spanners[0].to = last;

        assert_ne!(one, other);
    }

    #[test]
    fn a_grace_note_is_identified_and_still_compares_by_its_music() {
        let mut plain = one_measure(&[Step::C]);
        match &mut plain.parts[0].staves[0].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord
                .graces
                .push(Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth)),
            Event::Rest(_) => unreachable!("a note is a chord"),
        }
        let mut identified = plain.clone();
        identified.assign_ids();

        let grace_id = match &identified.parts[0].staves[0].measures[0].voices[0].events[0] {
            Event::Chord(chord) => chord.graces[0].notes[0].id,
            Event::Rest(_) => unreachable!("a note is a chord"),
        };
        assert!(grace_id.is_assigned(), "a grace note was left without one");
        assert_eq!(plain, identified);
    }

    #[test]
    fn a_grace_on_another_staff_is_different_music() {
        let home = Grace::single(Pitch::new(Step::B, 0, 3), NoteValue::Eighth);
        let shifted = Grace {
            staff_shift: 1,
            ..home.clone()
        };
        assert_eq!(home, home.clone());
        assert_ne!(home, shifted);
    }
}

/// A complete score.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Score {
    /// The last id handed out. Only ever goes up, so nothing is reused.
    ///
    /// Public because a score is built by literal all over the tests and the
    /// importer, and a private field forbids that outright — but it is
    /// bookkeeping, not content: leave it to [`Score::mint`] and
    /// [`Score::assign_ids`], and never write it by hand.
    ///
    /// Not serialised, for the same reason. It is one past the largest id in
    /// the score, so a saved copy could only ever disagree with what it was
    /// saved beside — and the way it would disagree is by handing out a number
    /// something already answers to. [`Score::assign_ids`] recovers it.
    #[serde(skip)]
    pub next_id: u64,
    pub info: ScoreInfo,
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Bracketed families, outermost first where they nest.
    #[serde(default)]
    pub groups: Vec<PartGroup>,
}

/// What a new score is made of.
///
/// One part, because a new document is a piece being started rather than an
/// arrangement being assembled: parts are added afterwards, and a piano — the
/// case this exists for — is one part with two staves, which the engraver
/// braces for that reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blank {
    /// One clef per staff, top to bottom. Two of them make a piano.
    pub clefs: Vec<Clef>,
    pub key: Key,
    pub time: TimeSignature,
    /// How many measures to lay out. At least one; a score with none has
    /// nowhere to put a note.
    pub measures: u32,
}

impl Blank {
    /// The staves an instrument asks for, and the usual everything else.
    pub fn of(instrument: Instrument) -> Self {
        Self {
            clefs: instrument.clefs(),
            ..Self::default()
        }
    }
}

impl Default for Blank {
    fn default() -> Self {
        Self {
            clefs: Instrument::default().clefs(),
            key: Key::C_MAJOR,
            time: TimeSignature::new(4, 4),
            measures: 8,
        }
    }
}

impl Score {
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty score to start writing in.
    ///
    /// Each bar holds one voice resting for its whole length, which is what a
    /// reader expects a blank score to look like and what an entered note now
    /// takes the time of.
    pub fn blank(blank: &Blank) -> Self {
        let bars = blank.measures.max(1);
        let staff = |clef: &Clef| {
            let measures = (1..=bars)
                .map(|number| {
                    let mut measure = Measure::new(number);
                    // Only the first states them; every later bar reads what is
                    // still in force, which is what a source writes too.
                    if number == 1 {
                        measure.attributes = MeasureAttributes {
                            clef: Some(*clef),
                            key: Some(blank.key.clone()),
                            time: Some(blank.time.clone()),
                            ..MeasureAttributes::default()
                        };
                    }
                    if number == bars {
                        measure.right_barline = Barline::Final;
                    }
                    let mut voice = Voice::new(1);
                    voice.events.push(Event::Rest(Rest::new(Duration::Measure)));
                    measure.voices.push(voice);
                    measure
                })
                .collect();
            Staff::new(measures)
        };

        let mut score = Self {
            parts: vec![Part {
                source_id: "P1".into(),
                staves: blank.clefs.iter().map(staff).collect(),
                ..Part::default()
            }],
            ..Self::default()
        };
        score.assign_ids();
        score
    }

    /// The form of quarter-tone sign the notes print, where they print one of
    /// the two; else `preferred`. No form is stored: the signs on the page say
    /// it. This reads every note, so ask once rather than for each bar.
    pub fn quarter_form(&self, preferred: QuarterForm) -> QuarterForm {
        let mut printed = None;
        let events = self
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events);
        for event in events {
            let Event::Chord(chord) = event else { continue };
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            for note in graces.chain(&chord.notes).filter(|note| note.visible) {
                let Some(sign) = note.accidental.filter(|sign| sign.quarters() % 2 != 0) else {
                    continue;
                };
                let form = if sign.is_arrowed() {
                    QuarterForm::Arrows
                } else {
                    QuarterForm::Stein
                };
                if printed.replace(form).is_some_and(|other| other != form) {
                    return preferred;
                }
            }
        }
        printed.unwrap_or(preferred)
    }

    /// Hands out an id no other thing in this score has had.
    pub fn mint(&mut self) -> Id {
        self.next_id += 1;
        Id(self.next_id)
    }

    /// The ids the next mints would hand out, in order: for a batch that must
    /// name what it inserts before it is applied.
    ///
    /// Every new thing in such a batch must carry one of these, since anything
    /// left unassigned is minted from the same numbers. The iterator holds no
    /// borrow, so the score can be edited while it is in use.
    pub fn unminted(&self) -> impl Iterator<Item = Id> + use<> {
        let start = self.next_id.max(self.largest_id());
        (start + 1..).map(Id)
    }

    /// Gives an id to everything built without one.
    ///
    /// The ordinary constructors leave ids unassigned, so that building a chord
    /// does not need a score to hand; this is what adopts them. The importer
    /// calls it before returning, and anything else that builds a score by hand
    /// should too.
    ///
    /// The counter also catches up with whatever it finds. A score assembled
    /// from parts that already carry ids would otherwise hand the next one out
    /// from wherever the counter happened to be, which is how a number
    /// something already answers to gets handed out a second time.
    pub fn assign_ids(&mut self) {
        // Collected first because minting borrows the score, and walking it
        // mutably at the same time would not.
        let mut next = self.next_id.max(self.largest_id());
        let mut mint = || {
            next += 1;
            Id(next)
        };
        if !self.info.id.is_assigned() {
            self.info.id = mint();
        }
        for part in &mut self.parts {
            if !part.id.is_assigned() {
                part.id = mint();
            }
            for spanner in &mut part.spanners {
                if !spanner.id.is_assigned() {
                    spanner.id = mint();
                }
            }
            for staff in &mut part.staves {
                if !staff.id.is_assigned() {
                    staff.id = mint();
                }
                for measure in &mut staff.measures {
                    if !measure.id.is_assigned() {
                        measure.id = mint();
                    }
                    for voice in &mut measure.voices {
                        for event in &mut voice.events {
                            match event {
                                Event::Chord(chord) => {
                                    if !chord.id.is_assigned() {
                                        chord.id = mint();
                                    }
                                    for note in &mut chord.notes {
                                        if !note.id.is_assigned() {
                                            note.id = mint();
                                        }
                                    }
                                    for grace in &mut chord.graces {
                                        if !grace.id.is_assigned() {
                                            grace.id = mint();
                                        }
                                        for note in &mut grace.notes {
                                            if !note.id.is_assigned() {
                                                note.id = mint();
                                            }
                                        }
                                    }
                                }
                                Event::Rest(rest) => {
                                    if !rest.id.is_assigned() {
                                        rest.id = mint();
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        for group in &mut self.groups {
            if !group.id.is_assigned() {
                group.id = mint();
            }
        }
        self.next_id = next;
    }

    /// Every id anything in the score answers to, in the order it is walked.
    ///
    /// Includes what is still unassigned, so that a caller checking a score it
    /// did not build itself can see that too.
    pub fn ids(&self) -> impl Iterator<Item = Id> + '_ {
        std::iter::once(self.info.id)
            .chain(self.parts.iter().flat_map(Part::ids))
            .chain(self.groups.iter().map(|group| group.id))
    }

    /// The largest id anything in the score answers to.
    fn largest_id(&self) -> u64 {
        self.ids().map(|id| id.0).max().unwrap_or(0)
    }

    /// The name of the innermost group of several parts that holds the part at
    /// `index`, on one line, where the part is shown as `shown` and that text is
    /// only its players' numbers ("1 2" under "Horns in F"): taken out on its
    /// own, such a part needs the group's name to say whose it is. `shown` is
    /// the text the caller sets for the part (its name, or its display name),
    /// since that is what the group's name would be put before. Text with a
    /// name of its own answers `None`, so a family's name ("Woodwinds") is never
    /// put before it, and so does a part with no text at all.
    pub fn group_name_of(&self, index: usize, shown: &str) -> Option<String> {
        if shown.chars().any(char::is_alphabetic) {
            return None;
        }
        self.groups
            .iter()
            .filter(|group| group.len() > 1 && group.contains(index))
            .min_by_key(|group| group.len())
            .and_then(|group| group.name.as_ref())
            .map(|name| name.replace('\n', " "))
    }

    /// What the part at `part` is called, or its group where the name is only
    /// its players' numbers. Empty where it has no name.
    pub fn part_name(&self, part: usize) -> String {
        let Some(found) = self.parts.get(part) else {
            return String::new();
        };
        let name = found
            .name
            .as_deref()
            .or(found.name_display.as_deref())
            .unwrap_or_default();
        // A group names parts that have text of their own only by numbers; one
        // with no text at all is left alone, as the engraver does.
        if name.is_empty() {
            return String::new();
        }
        self.group_name_of(part, name)
            .unwrap_or_else(|| name.to_owned())
    }

    /// The instrument of the part at `part`: its own, else the one its name
    /// says, else a piano for a nameless part of two staves.
    pub fn instrument_of(&self, part: usize) -> Option<Instrument> {
        let held = self.parts.get(part)?;
        held.instrument
            .or_else(|| self.instrument_by_name(part, held.transpose))
    }

    /// What the part at `part` is taken to play where a change of instrument
    /// or a rule of the score starts from it: [`Score::instrument_of`], but a
    /// "Bass" with no words to sing and no transposition is read as the voice
    /// and is the string bass, as it sounds under that name.
    pub fn played_instrument(&self, part: usize) -> Option<Instrument> {
        let held = self.parts.get(part)?;
        let found = self.instrument_of(part)?;
        let string_bass = found == Instrument::Bass
            && held.instrument.is_none()
            && held.transpose.is_none()
            && !held.sung();
        Some(if string_bass {
            Instrument::DoubleBass
        } else {
            found
        })
    }

    /// What plays a measure of the part at `part`: that of the switch in force,
    /// else [`Score::instrument_of`]. `None` where a switch names none and the
    /// part's name does not tell which.
    pub fn instrument_at(&self, part: usize, measure: usize) -> Option<Instrument> {
        let held = self.parts.get(part)?;
        let Some(switch) = held.switch_at(measure) else {
            return self.instrument_of(part);
        };
        switch.instrument.or_else(|| {
            // Another meaning of the name does not move a part that holds an
            // instrument to another family: a saxophone called "Alto" does not
            // start to sing.
            self.instrument_by_name(part, switch.transpose)
                .filter(|told| {
                    held.instrument
                        .is_none_or(|own| own.row().family == told.row().family)
                })
        })
    }

    /// What the name of the part at `part` tells, where no instrument is stated.
    fn instrument_by_name(&self, part: usize, transpose: Option<Transpose>) -> Option<Instrument> {
        let held = self.parts.get(part)?;
        let name = self.part_name(part);
        if name.is_empty() {
            return (held.staves.len() == 2).then_some(Instrument::Piano);
        }
        Instrument::from_name(&name, transpose)
    }

    /// This score with only the part `part`, for writing that part on its own,
    /// with the marks for every player that other parts hold.
    ///
    /// What is written is a score of its own, so the part's breaks become its
    /// breaks, and the full score's breaks and page staff sizes are dropped.
    ///
    /// Groups are dropped: they name parts by position, and a group around one
    /// part says nothing its own staves do not. `None` where no part has that
    /// id.
    pub fn part_alone(&self, part: Id) -> Option<Score> {
        let mut part = self
            .with_shared_marks(part)
            .parts
            .into_iter()
            .find(|candidate| candidate.id == part)?;
        for measure in part.staves.iter_mut().flat_map(|staff| &mut staff.measures) {
            measure.system_break = measure.part_break.take();
            measure.staff_size = None;
        }
        Some(Score {
            next_id: self.next_id,
            info: self.info.clone(),
            parts: vec![part],
            groups: Vec::new(),
        })
    }

    /// This score with the marks for every player that other parts hold
    /// repeated on the top staff of `part`, for engraving that part on its own.
    ///
    /// Only for showing: the repeated marks must never reach the document. They
    /// come after an event's own directions, so that the place of each of those
    /// in its list is unchanged.
    pub fn with_shared_marks(&self, part: Id) -> Score {
        let mut score = self.clone();
        let Some(shown) = self.parts.iter().position(|held| held.id == part) else {
            return score;
        };

        let mut shared = Vec::new();
        for (number, other) in self.parts.iter().enumerate() {
            if number == shown {
                continue;
            }
            for (staff, held) in other.staves.iter().enumerate() {
                // Words are told to be for every player by their style alone,
                // which a "Solo" lower down has too.
                let top = number == 0 && staff == 0;
                for (bar, events) in timed(held).iter().enumerate() {
                    for timed in events {
                        let directions = timed.event.directions();
                        let taken: Vec<usize> = (0..directions.len())
                            .filter_map(|index| metronome_words(directions, index))
                            .collect();
                        for (index, moment) in moments(timed) {
                            let direction = &directions[index];
                            if !is_repeated_in_parts(directions, index) || taken.contains(&index) {
                                continue;
                            }
                            shared.push(match direction.kind {
                                DirectionKind::Words { .. } if !top => continue,
                                DirectionKind::Words { .. } => Shared {
                                    bar,
                                    moment,
                                    words: Some(direction.clone()),
                                    mark: None,
                                    joined: false,
                                },
                                _ => {
                                    let words = metronome_words(directions, index)
                                        .map(|at| &directions[at]);
                                    // What the engraver asks of the two to set
                                    // them side by side.
                                    let joined = words.is_some_and(|words| {
                                        direction.align.is_none()
                                            && direction.shift == 0
                                            && matches!(
                                                words.align,
                                                None | Some(DirectionAlign::Left)
                                            )
                                            && (words.placement == Some(Placement::Below))
                                                == (direction.placement == Some(Placement::Below))
                                    });
                                    Shared {
                                        bar,
                                        moment,
                                        words: words.cloned(),
                                        mark: Some(direction.clone()),
                                        joined,
                                    }
                                }
                            });
                        }
                    }
                }
            }
        }
        // By bar, keeping score order. A rehearsal mark goes on last, which
        // stacks it outermost.
        shared.sort_by_key(|shared| {
            let rehearsal = shared
                .mark
                .as_ref()
                .is_some_and(|mark| matches!(mark.kind, DirectionKind::Rehearsal { .. }));
            (shared.bar, rehearsal)
        });

        let staves: Vec<_> = self.parts[shown].staves.iter().map(timed).collect();
        let Some(top) = staves.first() else {
            return score;
        };
        // What the part has at each moment of the bar being filled, repeated
        // marks included.
        let mut there: Vec<(DirectionKind, Beats)> = Vec::new();
        let mut filled = None;
        for Shared {
            bar,
            moment,
            words,
            mark,
            joined,
        } in shared
        {
            if filled != Some(bar) {
                filled = Some(bar);
                there = staves
                    .iter()
                    .filter_map(|bars| bars.get(bar))
                    .flatten()
                    .flat_map(|timed| {
                        moments(timed).map(|(index, moment)| {
                            (timed.event.directions()[index].kind.clone(), moment)
                        })
                    })
                    .collect();
            }
            let Some(events) = top.get(bar) else {
                continue;
            };
            let Some(host) = events
                .iter()
                .min_by_key(|timed| host_rank(timed.onset, timed.end, timed.number, moment))
            else {
                continue;
            };
            let has = |direction: &Direction| {
                there
                    .iter()
                    .any(|(kind, at)| repeats((&direction.kind, moment), (kind, *at)))
            };
            // Whether the words of this moment on the part's top staff are all
            // the ones the metronome mark was written with. It is then set
            // beside them, and otherwise it could be set after any of them.
            let worded = words.as_ref().is_some_and(|words| {
                let mut there = events
                    .iter()
                    .flat_map(|timed| {
                        let held = &score.parts[shown].staves[0].measures[bar].voices[timed.voice];
                        let directions = held.events[timed.index].directions().iter();
                        directions.filter(|held| {
                            timed.onset + held.offset == moment
                                && matches!(held.kind, DirectionKind::Words { .. })
                                && matches!(held.align, None | Some(DirectionAlign::Left))
                        })
                    })
                    .peekable();
                there.peek().is_some()
                    && there.all(|held| repeats((&words.kind, moment), (&held.kind, moment)))
            });
            // Words that come with no metronome mark, as "rit." does.
            let bare = mark.is_none();
            let words = words.filter(|words| !has(words));
            let mut mark = mark.filter(|mark| !has(mark));
            // Left without the words it was written with, the engraver would
            // set it after whatever other words the part has there.
            if let Some(mark) = &mut mark
                && matches!(mark.kind, DirectionKind::Metronome { .. })
                && mark.align.is_none()
                && !(joined && (words.is_some() || worded))
            {
                mark.align = Some(DirectionAlign::Left);
            }
            let lone = bare && words.is_some();

            for mut direction in words.into_iter().chain(mark) {
                direction.source_height = None;
                direction.shift = 0;
                direction.offset = moment - host.onset;
                there.push((direction.kind.clone(), moment));
                score.parts[shown].staves[0].measures[bar].voices[host.voice].events[host.index]
                    .directions_mut()
                    .push(direction);
            }

            // Nor may the part's own metronome mark move beside words added on
            // their own.
            if !lone {
                continue;
            }
            for timed in events {
                let directions = timed.event.directions();
                for (index, at) in moments(timed) {
                    if at == moment
                        && matches!(directions[index].kind, DirectionKind::Metronome { .. })
                        && directions[index].align.is_none()
                        && metronome_words(directions, index).is_none()
                    {
                        score.parts[shown].staves[0].measures[bar].voices[timed.voice].events
                            [timed.index]
                            .directions_mut()[index]
                            .align = Some(DirectionAlign::Left);
                    }
                }
            }
        }
        score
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

    const CLARINET: Transpose = Transpose {
        chromatic: -2,
        diatonic: -1,
        octave_change: 0,
    };

    /// A clarinet of six bars that takes a flute, at concert pitch, for bars 3
    /// and 4.
    fn clarinet_taking_a_flute() -> Part {
        let mut measures: Vec<Measure> = (1..=6).map(Measure::new).collect();
        measures[2].attributes.switch = Some(flute());
        measures[4].attributes.switch = Some(clarinet_again());
        Part {
            staves: vec![Staff::new(measures)],
            transpose: Some(CLARINET),
            instrument: Some(Instrument::ClarinetBFlat),
            ..Part::default()
        }
    }

    fn flute() -> InstrumentSwitch {
        InstrumentSwitch {
            instrument: Some(Instrument::Flute),
            ..InstrumentSwitch::default()
        }
    }

    fn clarinet_again() -> InstrumentSwitch {
        InstrumentSwitch {
            instrument: Some(Instrument::ClarinetBFlat),
            transpose: Some(CLARINET),
            short: Some("Cl.".to_owned()),
        }
    }

    #[test]
    fn switch_naming_none_is_told_within_the_parts_family() {
        let by = |diatonic, chromatic| Transpose {
            diatonic,
            chromatic,
            octave_change: 0,
        };
        let score = |name: &str, instrument, own, changed| {
            let mut measures: Vec<Measure> = (1..=2).map(Measure::new).collect();
            measures[1].attributes.switch = Some(InstrumentSwitch {
                transpose: Some(changed),
                ..InstrumentSwitch::default()
            });
            Score {
                parts: vec![Part {
                    name: Some(name.to_owned()),
                    instrument,
                    transpose: Some(own),
                    staves: vec![Staff::new(measures)],
                    ..Part::default()
                }],
                ..Score::default()
            }
        };
        let (alto, b_flat) = (by(-5, -9), by(-1, -2));
        let held = score("Alto", Some(Instrument::AltoSax), alto, b_flat);
        assert_eq!(held.instrument_at(0, 1), None);
        let unheld = score("Alto", None, alto, b_flat);
        assert_eq!(unheld.instrument_at(0, 1), Some(Instrument::Alto));
        let clarinet = score(
            "Clarinet",
            Some(Instrument::ClarinetBFlat),
            b_flat,
            by(-2, -3),
        );
        assert_eq!(clarinet.instrument_at(0, 1), Some(Instrument::ClarinetA));
    }

    #[test]
    fn switch_holds_to_the_next() {
        let part = clarinet_taking_a_flute();
        assert!(part.switches());
        let score = Score {
            parts: vec![part],
            ..Score::default()
        };
        let part = &score.parts[0];
        for (measure, switch, transpose, instrument) in [
            (0, None, Some(CLARINET), Instrument::ClarinetBFlat),
            (1, None, Some(CLARINET), Instrument::ClarinetBFlat),
            (2, Some(flute()), None, Instrument::Flute),
            (3, Some(flute()), None, Instrument::Flute),
            (
                4,
                Some(clarinet_again()),
                Some(CLARINET),
                Instrument::ClarinetBFlat,
            ),
        ] {
            assert_eq!(part.switch_at(measure), switch.as_ref(), "{measure}");
            assert_eq!(part.transpose_at(measure), transpose, "{measure}");
            assert_eq!(score.instrument_at(0, measure), Some(instrument));
        }
        assert_eq!(
            part.transposes(),
            [
                Some(CLARINET),
                Some(CLARINET),
                None,
                None,
                Some(CLARINET),
                Some(CLARINET)
            ]
        );
    }

    #[test]
    fn switch_past_the_end_is_the_last() {
        let mut part = clarinet_taking_a_flute();
        assert_eq!(part.switch_at(99), Some(&clarinet_again()));
        assert_eq!(part.transpose_at(99), Some(CLARINET));
        // A lower staff a file left longer than the first is read as the first
        // ends.
        part.staves
            .push(Staff::new((1..=8).map(Measure::new).collect()));
        assert_eq!(part.transposes().len(), 8);
        assert_eq!(part.transposes()[7], Some(CLARINET));
    }

    #[test]
    fn switch_stretches_start_with_the_parts_own() {
        let part = clarinet_taking_a_flute();
        assert_eq!(
            part.stretches(),
            [
                (0..2, None),
                (2..4, Some(&flute())),
                (4..6, Some(&clarinet_again())),
            ]
        );
        let plain = Part {
            staves: vec![Staff::new((1..=2).map(Measure::new).collect())],
            ..Part::default()
        };
        assert_eq!(plain.stretches(), [(0..2, None)]);
        assert!(!plain.switches());
    }

    #[test]
    fn a_measure_that_hides_a_signature_is_another_measure() {
        let shown = Measure::new(1);
        let mut key_hidden = Measure::new(1);
        key_hidden.attributes.key_hidden = true;
        let mut time_hidden = Measure::new(1);
        time_hidden.attributes.time_hidden = true;
        assert_ne!(shown, key_hidden);
        assert_ne!(shown, time_hidden);
        assert_ne!(key_hidden, time_hidden);

        // A save from before the flags existed shows its signatures.
        let mut json = serde_json::to_value(&key_hidden).expect("a measure serialises");
        let attributes = json["attributes"].as_object_mut().expect("an object");
        attributes.remove("key_hidden");
        attributes.remove("time_hidden");
        let read: Measure = serde_json::from_value(json).expect("an older measure reads");
        assert_eq!(read, shown);
    }

    #[test]
    fn expression_words_are_told_from_tempo_and_technique() {
        for yes in [
            "dolce",
            "espr.",
            "sempre",
            "cresc.",
            "con brio",
            "Ritornello",
        ] {
            assert!(is_expression(yes), "{yes}");
        }
        for no in [
            "più mosso",
            "rit.",
            "poco accel.",
            "a tempo",
            "pizz.",
            "con sord.",
            "Fine",
        ] {
            assert!(!is_expression(no), "{no}");
        }
    }

    #[test]
    fn technique_words_and_guitar_positions_are_for_their_staff() {
        let words = |text: &str, italic, bold| Direction {
            kind: DirectionKind::Words {
                text: text.to_owned(),
                italic,
                bold,
                size: None,
            },
            placement: Some(Placement::Above),
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        };
        let alteration = |text| is_for_the_score(&[words(text, true, false)], 0);
        for technique in [
            "pizz.",
            "arco",
            "Div.",
            "unis.",
            "sim.",
            "con sord.",
            "sempre legato",
            "pizz./arco",
            "dolce",
            "molto espress.",
        ] {
            assert!(!alteration(technique), "{technique}");
        }
        // Whole words only; what is not known stays as it was.
        for other in ["rit.", "a tempo", "Archaic", "simply", "rubato"] {
            assert!(alteration(other), "{other}");
        }

        let tempo = |text| is_tempo_words(&[words(text, false, true)], 0);
        for position in ["II", "V", "VII", "XII", "XII."] {
            assert!(!tempo(position), "{position}");
            assert!(!is_for_the_score(&[words(position, false, true)], 0));
        }
        for other in ["I", "Vivace", "V time"] {
            assert!(tempo(other), "{other}");
        }
    }

    #[test]
    fn words_for_the_score_are_told_by_style_side_and_neighbour() {
        let mark = |kind| Direction {
            kind,
            placement: None,
            source_height: None,
            offset: Beats::from_integer(0),
            shift: 0,
            align: None,
        };
        let words = |italic, bold, placement| Direction {
            placement,
            ..mark(DirectionKind::Words {
                text: "x".to_owned(),
                italic,
                bold,
                size: None,
            })
        };
        let metronome = mark(DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 0,
            per_minute: "96".to_owned(),
            parentheses: false,
        });
        let alone = |direction: Direction| is_for_the_score(&[direction], 0);
        let before = |first: &Direction, next: &Direction| {
            is_for_the_score(&[first.clone(), next.clone()], 0)
        };
        let plain = words(false, false, None);
        let tempo = words(false, true, None);
        let alteration = words(true, false, Some(Placement::Above));

        assert!(alone(tempo.clone()));
        assert!(alone(words(false, true, Some(Placement::Below))));
        assert!(alone(alteration.clone()));
        assert!(!alone(plain.clone()));
        assert!(!alone(words(false, false, Some(Placement::Above))));
        assert!(!alone(words(true, false, None)));
        assert!(!alone(words(true, false, Some(Placement::Below))));
        assert!(!alone(words(true, true, Some(Placement::Above))));

        assert!(before(&plain, &metronome));
        let moved = Direction {
            offset: Beats::new(1, 4),
            ..metronome.clone()
        };
        assert!(!before(&plain, &moved));
        let placed = Direction {
            align: Some(DirectionAlign::Left),
            ..metronome.clone()
        };
        assert!(!before(&plain, &placed));
        // Right before, not anywhere before.
        let dynamic = mark(DirectionKind::Dynamic("p".to_owned()));
        assert!(!is_for_the_score(
            &[plain.clone(), dynamic.clone(), metronome.clone()],
            0
        ));

        for line in [
            DirectionKind::DashesStart { number: 1 },
            DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::Down,
                dashed: false,
            },
        ] {
            assert!(!before(&tempo, &mark(line.clone())));
            assert!(!before(&alteration, &mark(line)));
        }

        for kind in [
            DirectionKind::Rehearsal {
                text: "A".to_owned(),
                enclosure: Enclosure::Rectangle,
            },
            DirectionKind::Segno,
            DirectionKind::Coda,
        ] {
            assert!(alone(mark(kind)));
        }
        assert!(alone(metronome));
        assert!(!alone(dynamic));
        assert!(!is_for_the_score(&[tempo], 1));
    }

    #[test]
    fn a_tempo_change_with_a_line_still_prints_in_another_part() {
        let repeated = |text: &str| {
            let part = || {
                let rest = Rest::new(Duration::new(NoteValue::Whole));
                let voice = Voice {
                    number: 1,
                    events: vec![Event::Rest(rest)],
                };
                Part {
                    staves: vec![Staff::new(vec![Measure {
                        voices: vec![voice],
                        ..Measure::default()
                    }])],
                    ..Part::default()
                }
            };
            let mut score = Score {
                parts: vec![part(), part()],
                ..Score::default()
            };
            score.assign_ids();
            let mark = |kind| Direction {
                kind,
                placement: Some(Placement::Above),
                source_height: None,
                offset: Beats::from_integer(0),
                shift: 0,
                align: None,
            };
            let words = mark(DirectionKind::Words {
                text: text.to_owned(),
                italic: true,
                bold: false,
                size: None,
            });
            *score.parts[0].staves[0].measures[0].voices[0].events[0].directions_mut() =
                vec![words, mark(DirectionKind::DashesStart { number: 1 })];
            let shown = score.with_shared_marks(score.parts[1].id);
            shown.parts[1].staves[0].measures[0].voices[0].events[0]
                .directions()
                .len()
        };
        // The words alone, without the line.
        assert_eq!(repeated("rit."), 1);
        assert_eq!(repeated("con sord."), 0);
        assert_eq!(repeated("senza rit."), 0);
    }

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
    fn a_clef_change_round_trips_through_json() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.clef_change = Some(Clef::BASS);
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.clef_change, Some(Clef::BASS));

        // An older save never wrote the key at all.
        let mut without_key: serde_json::Value =
            serde_json::to_value(&chord).expect("a chord serialises to a value");
        without_key
            .as_object_mut()
            .expect("a chord serialises as an object")
            .remove("clef_change");
        let read: Chord =
            serde_json::from_value(without_key).expect("a chord without the key reads back");
        assert_eq!(read.clef_change, None);
    }

    #[test]
    fn a_part_saved_without_print_flags_prints_both_names() {
        let part = Part {
            name: Some("Guitar".into()),
            print_name: false,
            print_abbreviation: false,
            ..Part::default()
        };
        let mut saved = serde_json::to_value(&part).expect("a part serialises to a value");
        let object = saved
            .as_object_mut()
            .expect("a part serialises as an object");
        object.remove("print_name");
        object.remove("print_abbreviation");
        let read: Part = serde_json::from_value(saved).expect("a part without the keys reads back");
        assert!(read.print_name && read.print_abbreviation);
        assert!(Part::default().print_name && Part::default().print_abbreviation);
    }

    /// A tuplet style that differs from the default in both fields.
    fn forced_tuplet_style() -> TupletStyle {
        TupletStyle {
            number: TupletNumber::Hidden,
            bracket: TupletBracket::Shown,
            placement: Some(Placement::Below),
        }
    }

    #[test]
    fn a_chord_saved_without_a_tuplet_style_reads_the_default() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.tuplet_style = forced_tuplet_style();
        let mut saved = serde_json::to_value(&chord).expect("a chord serialises to a value");
        let object = saved
            .as_object_mut()
            .expect("a chord serialises as an object");
        assert!(object.remove("tuplet_style").is_some());
        let read: Chord =
            serde_json::from_value(saved).expect("a chord without the key reads back");
        assert_eq!(read.tuplet_style, TupletStyle::default());
    }

    #[test]
    fn a_rest_saved_without_a_tuplet_style_reads_the_default() {
        let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
        rest.tuplet_style = forced_tuplet_style();
        let mut saved = serde_json::to_value(&rest).expect("a rest serialises to a value");
        let object = saved
            .as_object_mut()
            .expect("a rest serialises as an object");
        assert!(object.remove("tuplet_style").is_some());
        let read: Rest = serde_json::from_value(saved).expect("a rest without the key reads back");
        assert_eq!(read.tuplet_style, TupletStyle::default());
    }

    #[test]
    fn a_lyric_saved_without_an_alignment_is_centred() {
        let lyric = Lyric {
            number: 1,
            text: "La".into(),
            syllabic: Syllabic::Single,
            extend: false,
            align: LyricAlign::Left,
        };
        let mut saved = serde_json::to_value(&lyric).expect("a lyric serialises to a value");
        let object = saved
            .as_object_mut()
            .expect("a lyric serialises as an object");
        assert!(object.remove("align").is_some());
        let read: Lyric =
            serde_json::from_value(saved).expect("a lyric without the key reads back");
        assert_eq!(read.align, LyricAlign::Center);
    }

    #[test]
    fn a_tuplet_style_saved_without_a_placement_keeps_the_stem_side() {
        let mut saved =
            serde_json::to_value(forced_tuplet_style()).expect("a style serialises to a value");
        let object = saved
            .as_object_mut()
            .expect("a style serialises as an object");
        assert!(object.remove("placement").is_some());
        let read: TupletStyle =
            serde_json::from_value(saved).expect("a style without the key reads back");
        assert_eq!(read.placement, None);
        assert_eq!(read.number, TupletNumber::Hidden);
    }

    #[test]
    fn a_tuplet_style_takes_part_in_equality() {
        let plain = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        let mut styled = plain.clone();
        styled.tuplet_style = forced_tuplet_style();
        assert_ne!(plain, styled);

        let plain = Rest::new(Duration::new(NoteValue::Quarter));
        let mut styled = plain.clone();
        styled.tuplet_style = forced_tuplet_style();
        assert_ne!(plain, styled);
    }

    #[test]
    fn a_staff_shift_defaults_to_the_chords_own_staff() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));

        // An older save never wrote the key at all.
        let mut without_key: serde_json::Value =
            serde_json::to_value(&chord).expect("a chord serialises to a value");
        without_key
            .as_object_mut()
            .expect("a chord serialises as an object")
            .remove("staff_shift");
        let read: Chord =
            serde_json::from_value(without_key).expect("a chord without the key reads back");
        assert_eq!(read.staff_shift, 0);

        chord.staff_shift = 1;
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.staff_shift, 1);
    }

    #[test]
    fn an_octave_line_round_trips_through_json() {
        let kind = SpannerKind::OctaveLine { octaves: 1 };
        let json = serde_json::to_string(&kind).expect("a spanner kind serialises");
        assert_eq!(json, r#"{"OctaveLine":{"octaves":1}}"#);
        let read: SpannerKind = serde_json::from_str(&json).expect("it reads back");
        assert_eq!(read, kind);
    }

    #[test]
    fn a_signature_alters_the_steps_it_writes_and_no_others() {
        // A note on the F line in G major sounds F sharp with nothing printed
        // beside it, which is what a click on that line has to be spelled as.
        assert_eq!(Key::Fifths(1).alteration_quarters(Step::F), 2);
        assert_eq!(Key::Fifths(1).alteration_quarters(Step::C), 0);
        // Two flats are B and E, in that order.
        assert_eq!(Key::Fifths(-2).alteration_quarters(Step::B), -2);
        assert_eq!(Key::Fifths(-2).alteration_quarters(Step::E), -2);
        assert_eq!(Key::Fifths(-2).alteration_quarters(Step::A), 0);
        assert_eq!(Key::C_MAJOR.alteration_quarters(Step::B), 0);
        // Past seven the signature has run out of steps to alter.
        assert_eq!(Key::Fifths(7).alteration_quarters(Step::B), 2);
        assert_eq!(
            Key::Custom(vec![(Step::D, Accidental::Flat)]).alteration_quarters(Step::D),
            -2
        );
        assert_eq!(
            Key::Custom(vec![(Step::D, Accidental::Flat)]).alteration_quarters(Step::E),
            0
        );
    }

    #[test]
    fn alto_clef_puts_f3_on_the_bottom_line() {
        let bottom = Clef::ALTO.bottom_line_position();
        assert_eq!(bottom, Pitch::new(Step::F, 0, 3).diatonic_position());
    }

    #[test]
    fn beat_length_answers_the_unit_a_simple_metre_divides_into() {
        assert_eq!(TimeSignature::new(4, 4).beat_length(), Beats::new(1, 4));
        assert_eq!(TimeSignature::new(3, 4).beat_length(), Beats::new(1, 4));
        assert_eq!(TimeSignature::new(2, 2).beat_length(), Beats::new(1, 2));
    }

    #[test]
    fn beat_length_answers_a_dotted_unit_for_a_compound_metre() {
        // 3/8 is one beat that happens to be written as three eighths, so its
        // three notes are beamed together rather than left standing apart.
        assert_eq!(TimeSignature::new(3, 8).beat_length(), Beats::new(3, 8));
        assert_eq!(TimeSignature::new(6, 8).beat_length(), Beats::new(3, 8));
        assert_eq!(TimeSignature::new(9, 8).beat_length(), Beats::new(3, 8));
        assert_eq!(TimeSignature::new(12, 8).beat_length(), Beats::new(3, 8));
        // 6/4 divides no more coarsely than an eighth note, so the rule does
        // not treat it as compound: it answers a plain quarter, same as 4/4.
        assert_eq!(TimeSignature::new(6, 4).beat_length(), Beats::new(1, 4));
    }

    #[test]
    fn beat_length_answers_a_default_the_engraver_overrides_with_written_groups() {
        // An additive metre states its own grouping, so a beamer or a
        // quantiser should read TimeSignature::groups before falling back to
        // beat_length; see crates/otofu-engrave/src/beam.rs's beat_starts,
        // which does exactly that.
        let time = TimeSignature::grouped(vec![3, 2], 8);
        assert_eq!(time.beat_length(), Beats::new(1, 8));
        assert_eq!(time.groups(), &[3, 2]);
    }

    #[test]
    fn a_blank_score_is_one_part_of_silent_bars() {
        let score = Score::blank(&Blank::default());
        assert_eq!(score.parts.len(), 1);
        assert_eq!(score.parts[0].staves.len(), 2);
        for staff in &score.parts[0].staves {
            assert_eq!(staff.measures.len(), 8);
            // One voice resting for the whole bar, which is what a blank score
            // looks like and what an entered note takes the time of.
            assert!(staff.measures.iter().all(|bar| matches!(
                bar.voices.as_slice(),
                [voice] if matches!(
                    voice.events.as_slice(),
                    [Event::Rest(rest)] if rest.duration == Duration::Measure
                )
            )));
            assert_eq!(staff.measures[7].right_barline, Barline::Final);
            // Stated once and read on afterwards, which is what a source does.
            assert!(staff.measures[1].attributes.clef.is_none());
        }
        let staves = &score.parts[0].staves;
        assert_eq!(staves[0].measures[0].attributes.clef, Some(Clef::TREBLE));
        assert_eq!(staves[1].measures[0].attributes.clef, Some(Clef::BASS));
        // Everything carries an id, so a click on any of it names something.
        assert!(score.parts[0].id.is_assigned());
        assert!(staves[0].measures[0].id.is_assigned());
    }

    #[test]
    fn silence_is_written_as_rests_a_reader_can_take_in() {
        let four = TimeSignature::new(4, 4);
        let value = |value| Duration::new(value);
        // A whole bar of it is the bar's own rest, whatever the metre.
        assert_eq!(
            four.rests(Beats::from_integer(0), Beats::from_integer(1)),
            vec![Duration::Measure]
        );
        // Three beats from the first: a half rest may start there, so it does.
        assert_eq!(
            four.rests(Beats::from_integer(0), Beats::new(3, 4)),
            vec![value(NoteValue::Half), value(NoteValue::Quarter)]
        );
        // The same three beats from the second: a half rest may not start on
        // the second beat, so the quarter comes first.
        assert_eq!(
            four.rests(Beats::new(1, 4), Beats::new(3, 4)),
            vec![value(NoteValue::Quarter), value(NoteValue::Half)]
        );
        assert_eq!(
            four.rests(Beats::new(1, 8), Beats::new(7, 8)),
            vec![
                value(NoteValue::Eighth),
                value(NoteValue::Quarter),
                value(NoteValue::Half)
            ]
        );
        // Nothing longer than the bar, whatever is asked for.
        let three = TimeSignature::new(3, 4);
        assert_eq!(
            three.rests(Beats::new(1, 4), Beats::new(1, 2)),
            vec![value(NoteValue::Quarter), value(NoteValue::Quarter)]
        );
        assert!(
            four.rests(Beats::from_integer(0), Beats::from_integer(0))
                .is_empty()
        );
    }

    #[test]
    fn a_numerator_is_read_in_its_groups() {
        for (text, groups) in [
            ("5", Some(vec![5])),
            ("3+2", Some(vec![3, 2])),
            ("３＋２", Some(vec![3, 2])),
            ("3+", None),
            ("0", None),
            ("65", None),
        ] {
            assert_eq!(read_groups(text), groups, "{text}");
        }
    }

    #[test]
    fn rests_of_an_additive_metre_stop_at_each_group() {
        let five = TimeSignature::grouped(vec![3, 2], 8);
        let value = |value| Duration::new(value);
        // From the second eighth: two of the first group, then the second whole.
        assert_eq!(
            five.rests(Beats::new(1, 8), Beats::new(1, 2)),
            vec![
                value(NoteValue::Eighth),
                value(NoteValue::Eighth),
                value(NoteValue::Quarter)
            ]
        );
        // From the fourth, which starts a group.
        assert_eq!(
            five.rests(Beats::new(3, 8), Beats::new(1, 4)),
            vec![value(NoteValue::Quarter)]
        );
    }

    #[test]
    fn a_length_no_run_of_values_expresses_is_written_as_it_is() {
        // A third of a beat, which is a tuplet's remainder and not a rest any
        // run of written values adds up to.
        let four = TimeSignature::new(4, 4);
        assert_eq!(
            four.rests(Beats::from_integer(0), Beats::new(1, 12)),
            vec![Duration::Exact(Beats::new(1, 12))]
        );
    }

    #[test]
    fn a_blank_score_has_at_least_one_bar() {
        let score = Score::blank(&Blank {
            clefs: vec![Clef::TREBLE],
            measures: 0,
            ..Blank::default()
        });
        assert_eq!(score.parts[0].staves[0].measures.len(), 1);
    }

    #[test]
    fn a_fermata_round_trips_through_json() {
        let mut rest = Rest::new(Duration::new(NoteValue::Half));
        rest.fermata = Some(Fermata {
            shape: FermataShape::Long,
            placement: Some(Placement::Below),
        });
        let json = serde_json::to_string(&rest).expect("a rest serialises");
        let read: Rest = serde_json::from_str(&json).expect("a rest reads back");
        assert_eq!(read.fermata, rest.fermata);

        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.fermata = Some(Fermata::default());
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.fermata, Some(Fermata::default()));

        // An older save never wrote the key at all, on either kind of event.
        let mut chord_without_key: serde_json::Value =
            serde_json::to_value(&chord).expect("a chord serialises to a value");
        chord_without_key
            .as_object_mut()
            .expect("a chord serialises as an object")
            .remove("fermata");
        let read: Chord =
            serde_json::from_value(chord_without_key).expect("a chord without the key reads back");
        assert_eq!(read.fermata, None);

        let mut rest_without_key: serde_json::Value =
            serde_json::to_value(&rest).expect("a rest serialises to a value");
        rest_without_key
            .as_object_mut()
            .expect("a rest serialises as an object")
            .remove("fermata");
        let read: Rest =
            serde_json::from_value(rest_without_key).expect("a rest without the key reads back");
        assert_eq!(read.fermata, None);
    }

    #[test]
    fn an_ornament_round_trips_through_json() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.ornament = Some(Ornament {
            kind: OrnamentKind::Turn,
            placement: Some(Placement::Below),
            accidental_above: Some(Accidental::Sharp),
            accidental_below: Some(Accidental::Natural),
        });
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.ornament, chord.ornament);

        let mut plain = Chord::single(Pitch::new(Step::D, 0, 4), Duration::new(NoteValue::Quarter));
        plain.ornament = Some(Ornament::new(OrnamentKind::Trill));
        let json = serde_json::to_string(&plain).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.ornament, plain.ornament);

        // An older save never wrote the key at all.
        let mut chord_without_key: serde_json::Value =
            serde_json::to_value(&chord).expect("a chord serialises to a value");
        chord_without_key
            .as_object_mut()
            .expect("a chord serialises as an object")
            .remove("ornament");
        let read: Chord =
            serde_json::from_value(chord_without_key).expect("a chord without the key reads back");
        assert_eq!(read.ornament, None);

        // An ornament saved before the accidental fields existed loads with
        // both `None`.
        let read: Ornament = serde_json::from_str(r#"{"kind":"Trill"}"#)
            .expect("an ornament without the accidental keys reads back");
        assert_eq!(read, Ornament::new(OrnamentKind::Trill));
    }

    #[test]
    fn an_arpeggio_and_a_tremolo_round_trip_through_json() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.arpeggio = Some(Arpeggio::Rolled {
            direction: Some(RollDirection::Down),
        });
        chord.tremolo = Some(Tremolo::single(3));
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.arpeggio, chord.arpeggio);
        assert_eq!(read.tremolo, chord.tremolo);

        // An older save never wrote either key.
        let mut without_keys: serde_json::Value =
            serde_json::to_value(&chord).expect("a chord serialises to a value");
        let object = without_keys
            .as_object_mut()
            .expect("a chord serialises as an object");
        object.remove("arpeggio");
        object.remove("tremolo");
        let read: Chord =
            serde_json::from_value(without_keys).expect("a chord without the keys reads back");
        assert_eq!(read.arpeggio, None);
        assert_eq!(read.tremolo, None);
    }

    #[test]
    fn a_chord_saved_before_cue_notes_reads_full_size() {
        let chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        let mut chord_json = serde_json::to_value(&chord).expect("a chord serialises to a value");
        let object = chord_json.as_object_mut().expect("a chord is an object");
        object.remove("cue");
        object.remove("cue_sounds");
        object["notes"][0]
            .as_object_mut()
            .expect("a note is an object")
            .remove("fingering");
        let read: Chord = serde_json::from_value(chord_json).expect("an older chord reads back");
        assert!(!read.cue);
        assert!(!read.cue_sounds);
        assert_eq!(read.notes[0].fingering, None);

        let rest = Rest::new(Duration::new(NoteValue::Quarter));
        let mut rest_json = serde_json::to_value(&rest).expect("a rest serialises to a value");
        rest_json
            .as_object_mut()
            .expect("a rest is an object")
            .remove("cue");
        let read: Rest = serde_json::from_value(rest_json).expect("an older rest reads back");
        assert!(!read.cue);
    }

    #[test]
    fn a_cue_chord_and_a_fingering_round_trip() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.cue = true;
        chord.cue_sounds = true;
        chord.notes[0].fingering = Some(Fingering {
            text: "12".to_string(),
            placement: Some(Placement::Below),
        });
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read, chord);
        assert!(read.cue && read.cue_sounds);
        assert_eq!(read.notes[0].fingering, chord.notes[0].fingering);

        let mut rest = Rest::new(Duration::new(NoteValue::Quarter));
        rest.cue = true;
        let json = serde_json::to_string(&rest).expect("a rest serialises");
        let read: Rest = serde_json::from_str(&json).expect("a rest reads back");
        assert_eq!(read, rest);
        assert!(read.cue);

        // Equality has to see each new field, or a round trip would pass
        // without checking it.
        let plain = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        let cue = Chord {
            cue: true,
            ..plain.clone()
        };
        let sounding = Chord {
            cue_sounds: true,
            ..plain.clone()
        };
        assert_ne!(plain, cue);
        assert_ne!(plain, sounding);
        let plain_rest = Rest::new(Duration::new(NoteValue::Quarter));
        assert_ne!(
            plain_rest,
            Rest {
                cue: true,
                ..plain_rest.clone()
            }
        );
        let mut fingered = Note::new(Pitch::new(Step::C, 0, 4));
        let unfingered = fingered.clone();
        fingered.fingering = Some(Fingering {
            text: "3".to_string(),
            placement: None,
        });
        assert_ne!(fingered, unfingered);
        let mut other_side = fingered.clone();
        other_side.fingering = Some(Fingering {
            text: "3".to_string(),
            placement: Some(Placement::Above),
        });
        assert_ne!(fingered, other_side);
    }

    #[test]
    fn fields_saved_before_the_additions_read_as_before() {
        let note = Note::new(Pitch::new(Step::C, 0, 4));
        let mut json = serde_json::to_value(&note).expect("a note serialises to a value");
        json.as_object_mut()
            .expect("a note is an object")
            .remove("accidental_parentheses");
        let read: Note = serde_json::from_value(json).expect("an older note reads back");
        assert!(!read.accidental_parentheses);

        let rest = Rest::new(Duration::new(NoteValue::Quarter));
        let mut json = serde_json::to_value(&rest).expect("a rest serialises to a value");
        json.as_object_mut()
            .expect("a rest is an object")
            .remove("position");
        let read: Rest = serde_json::from_value(json).expect("an older rest reads back");
        assert_eq!(read.position, None);

        let part = Part::default();
        let mut json = serde_json::to_value(&part).expect("a part serialises to a value");
        let object = json.as_object_mut().expect("a part is an object");
        object.remove("name_display");
        object.remove("abbreviation_display");
        let read: Part = serde_json::from_value(json).expect("an older part reads back");
        assert_eq!(read.name_display, None);
        assert_eq!(read.abbreviation_display, None);
    }

    #[test]
    fn the_addition_fields_round_trip() {
        let mut note = Note::new(Pitch::new(Step::F, 1, 4));
        note.accidental_parentheses = true;
        let json = serde_json::to_string(&note).expect("a note serialises");
        let read: Note = serde_json::from_str(&json).expect("a note reads back");
        assert_eq!(read, note);
        assert!(read.accidental_parentheses);
        assert_ne!(read, Note::new(Pitch::new(Step::F, 1, 4)));

        let mut rest = Rest::new(Duration::new(NoteValue::Whole));
        rest.position = Some((Step::D, 5));
        let json = serde_json::to_string(&rest).expect("a rest serialises");
        let read: Rest = serde_json::from_str(&json).expect("a rest reads back");
        assert_eq!(read, rest);
        assert_eq!(read.position, Some((Step::D, 5)));
        let plain = Rest::new(Duration::new(NoteValue::Whole));
        assert_ne!(read, plain);
        let other = Rest {
            position: Some((Step::D, 4)),
            ..rest.clone()
        };
        assert_ne!(read, other);

        let part = Part {
            name_display: Some("Clarinets in B\u{266d}\nI, II".to_string()),
            abbreviation_display: Some("Cl.".to_string()),
            ..Part::default()
        };
        let json = serde_json::to_string(&part).expect("a part serialises");
        let read: Part = serde_json::from_str(&json).expect("a part reads back");
        assert_eq!(read, part);
        assert_eq!(read.name_display, part.name_display);
        assert_eq!(read.abbreviation_display, part.abbreviation_display);
        assert_ne!(
            read,
            Part {
                name_display: None,
                ..part.clone()
            }
        );
        assert_ne!(
            read,
            Part {
                abbreviation_display: None,
                ..part.clone()
            }
        );
    }

    #[test]
    fn a_tremolo_saved_before_pairs_reads_as_single() {
        let read: Tremolo =
            serde_json::from_str(r#"{"strokes":3}"#).expect("an old tremolo reads back");
        assert_eq!(read, Tremolo::single(3));
        assert!(!read.alternates_with_next);
    }

    #[test]
    fn a_two_chord_tremolo_round_trips_through_json() {
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Half));
        chord.tremolo = Some(Tremolo::alternating(2));
        let json = serde_json::to_string(&chord).expect("a chord serialises");
        let read: Chord = serde_json::from_str(&json).expect("a chord reads back");
        assert_eq!(read.tremolo, chord.tremolo);
    }

    #[test]
    fn a_pair_needs_equal_halved_durations() {
        let paired = Duration::new(NoteValue::Half).with_tuplet(TREMOLO_PAIR_RATIO);
        let mut first = Chord::single(Pitch::new(Step::C, 0, 4), paired);
        first.tremolo = Some(Tremolo::alternating(3));
        let second = Chord::single(Pitch::new(Step::E, 0, 4), paired);

        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(first.clone()));
        voice.events.push(Event::Chord(second.clone()));
        assert_eq!(voice.tremolo_partner(0), Some(1));
        assert_eq!(voice.tremolo_pair_of(1), Some((0, 1)));

        // A flag left on a pair's second chord does not let it open a second
        // pair with the chord after it.
        let mut chained = Voice::new(1);
        chained.events.push(Event::Chord(first.clone()));
        chained.events.push(Event::Chord(first.clone()));
        chained.events.push(Event::Chord(second.clone()));
        assert_eq!(chained.tremolo_partner(1), None);
        assert_eq!(chained.tremolo_pair_of(1), Some((0, 1)));
        assert_eq!(chained.tremolo_pair_of(2), None);

        // The next event is a rest, not a chord.
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(first.clone()));
        voice.events.push(Event::Rest(Rest::new(paired)));
        assert_eq!(voice.tremolo_partner(0), None);

        // The values differ.
        let mut differing_second = second.clone();
        differing_second.duration =
            Duration::new(NoteValue::Quarter).with_tuplet(TREMOLO_PAIR_RATIO);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(first.clone()));
        voice.events.push(Event::Chord(differing_second));
        assert_eq!(voice.tremolo_partner(0), None);

        // The ratio is missing.
        let mut unranked_first = first.clone();
        unranked_first.duration = Duration::new(NoteValue::Half);
        let mut unranked_second = second.clone();
        unranked_second.duration = Duration::new(NoteValue::Half);
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(unranked_first));
        voice.events.push(Event::Chord(unranked_second));
        assert_eq!(voice.tremolo_partner(0), None);

        // The ratio is 3:2, not 2:1.
        let triplet = Duration::new(NoteValue::Half).with_tuplet(TupletRatio::new(3, 2));
        let mut triplet_first = first.clone();
        triplet_first.duration = triplet;
        let mut triplet_second = second.clone();
        triplet_second.duration = triplet;
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(triplet_first));
        voice.events.push(Event::Chord(triplet_second));
        assert_eq!(voice.tremolo_partner(0), None);

        // The flag is on the last event: no next event to pair with.
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(second.clone()));
        voice.events.push(Event::Chord(first.clone()));
        assert_eq!(voice.tremolo_partner(1), None);

        // A single tremolo does not open a pair.
        let mut single = first.clone();
        single.tremolo = Some(Tremolo::single(3));
        let mut voice = Voice::new(1);
        voice.events.push(Event::Chord(single));
        voice.events.push(Event::Chord(second));
        assert_eq!(voice.tremolo_partner(0), None);
    }

    #[test]
    fn fermata_glyphs_name_both_sides() {
        assert_eq!(FermataShape::Normal.glyph_name(true), "fermataAbove");
        assert_eq!(FermataShape::Normal.glyph_name(false), "fermataBelow");
        assert_eq!(FermataShape::Short.glyph_name(true), "fermataShortAbove");
        assert_eq!(FermataShape::Short.glyph_name(false), "fermataShortBelow");
        assert_eq!(FermataShape::Long.glyph_name(true), "fermataLongAbove");
        assert_eq!(FermataShape::Long.glyph_name(false), "fermataLongBelow");
        assert_eq!(
            FermataShape::VeryShort.glyph_name(true),
            "fermataVeryShortAbove"
        );
        assert_eq!(
            FermataShape::VeryShort.glyph_name(false),
            "fermataVeryShortBelow"
        );
        assert_eq!(
            FermataShape::VeryLong.glyph_name(true),
            "fermataVeryLongAbove"
        );
        assert_eq!(
            FermataShape::VeryLong.glyph_name(false),
            "fermataVeryLongBelow"
        );
    }

    #[test]
    fn ornament_glyphs_match_smufl() {
        assert_eq!(OrnamentKind::Trill.glyph_name(), "ornamentTrill");
        assert_eq!(OrnamentKind::Mordent.glyph_name(), "ornamentMordent");
        assert_eq!(
            OrnamentKind::InvertedMordent.glyph_name(),
            "ornamentShortTrill"
        );
        assert_eq!(OrnamentKind::Turn.glyph_name(), "ornamentTurn");
        assert_eq!(
            OrnamentKind::InvertedTurn.glyph_name(),
            "ornamentTurnInverted"
        );
        assert_eq!(OrnamentKind::DelayedTurn.glyph_name(), "ornamentTurn");
        assert_eq!(
            OrnamentKind::DelayedInvertedTurn.glyph_name(),
            "ornamentTurnInverted"
        );
        assert_eq!(OrnamentKind::SlashedTurn.glyph_name(), "ornamentTurnSlash");
    }

    #[test]
    fn delayed_kinds_are_delayed() {
        assert!(OrnamentKind::DelayedTurn.is_delayed());
        assert!(OrnamentKind::DelayedInvertedTurn.is_delayed());
        assert!(!OrnamentKind::Turn.is_delayed());
        assert!(!OrnamentKind::InvertedTurn.is_delayed());
        assert!(!OrnamentKind::SlashedTurn.is_delayed());
        assert!(!OrnamentKind::Trill.is_delayed());
        assert!(!OrnamentKind::Mordent.is_delayed());
        assert!(!OrnamentKind::InvertedMordent.is_delayed());
    }

    #[test]
    fn trill_line_kind_round_trips() {
        let json =
            serde_json::to_string(&SpannerKind::TrillLine).expect("a spanner kind serialises");
        assert_eq!(json, r#""TrillLine""#);
        let read: SpannerKind = serde_json::from_str(&json).expect("it reads back");
        assert_eq!(read, SpannerKind::TrillLine);
    }

    #[test]
    fn breath_marks_and_caesuras_round_trip() {
        for (mark, expected) in [
            (
                Articulation::BreathMark(BreathShape::Comma),
                r#"{"BreathMark":"Comma"}"#,
            ),
            (
                Articulation::BreathMark(BreathShape::UpBow),
                r#"{"BreathMark":"UpBow"}"#,
            ),
            (
                Articulation::Caesura(CaesuraShape::Single),
                r#"{"Caesura":"Single"}"#,
            ),
        ] {
            let json = serde_json::to_string(&mark).expect("an articulation serialises");
            assert_eq!(json, expected);
            let read: Articulation = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(read, mark);
            assert!(mark.follows_the_note());
        }
        assert!(!Articulation::Tenuto.follows_the_note());
        // Neither side changes the shape.
        let caesura = Articulation::Caesura(CaesuraShape::Thick);
        assert_eq!(caesura.glyph_name(true), caesura.glyph_name(false));
    }

    #[test]
    fn segno_and_coda_round_trip() {
        for (kind, expected) in [
            (DirectionKind::Segno, r#""Segno""#),
            (DirectionKind::Coda, r#""Coda""#),
        ] {
            let json = serde_json::to_string(&kind).expect("a direction kind serialises");
            assert_eq!(json, expected);
            let read: DirectionKind = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(read, kind);
        }
    }

    #[test]
    fn bowing_marks_round_trip() {
        for (mark, expected) in [
            (Articulation::UpBow, r#""UpBow""#),
            (Articulation::DownBow, r#""DownBow""#),
        ] {
            let json = serde_json::to_string(&mark).expect("an articulation serialises");
            assert_eq!(json, expected);
            let read: Articulation = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(read, mark);
            assert!(mark.is_technical());
            assert!(!mark.follows_the_note());
            assert_eq!(mark.glyph_name(true), mark.glyph_name(false));
        }
        assert_eq!(Articulation::UpBow.glyph_name(true), "stringsUpBow");
        assert_eq!(Articulation::DownBow.glyph_name(true), "stringsDownBow");
        assert!(!Articulation::Tenuto.is_technical());
        assert!(!Articulation::BreathMark(BreathShape::Comma).is_technical());
    }

    #[test]
    fn playing_marks_round_trip() {
        use Articulation as A;
        for (mark, json, above, below) in [
            (
                A::Spiccato,
                r#""Spiccato""#,
                "articStaccatissimoStrokeAbove",
                "articStaccatissimoStrokeBelow",
            ),
            (
                A::SoftAccent,
                r#""SoftAccent""#,
                "articSoftAccentAbove",
                "articSoftAccentBelow",
            ),
            (
                A::Stress,
                r#""Stress""#,
                "articStressAbove",
                "articStressBelow",
            ),
            (
                A::Unstress,
                r#""Unstress""#,
                "articUnstressAbove",
                "articUnstressBelow",
            ),
            (
                A::Harmonic,
                r#""Harmonic""#,
                "stringsHarmonic",
                "stringsHarmonic",
            ),
            (A::OpenString, r#""OpenString""#, "fingering0", "fingering0"),
            (
                A::ThumbPosition,
                r#""ThumbPosition""#,
                "stringsThumbPosition",
                "stringsThumbPosition",
            ),
            (
                A::SnapPizzicato,
                r#""SnapPizzicato""#,
                "pluckedSnapPizzicatoAbove",
                "pluckedSnapPizzicatoBelow",
            ),
            (
                A::Fingernails,
                r#""Fingernails""#,
                "pluckedWithFingernails",
                "pluckedWithFingernails",
            ),
            (
                A::Stopped,
                r#""Stopped""#,
                "brassMuteClosed",
                "brassMuteClosed",
            ),
            (
                A::HalfStopped,
                r#""HalfStopped""#,
                "pictHalfOpen2",
                "pictHalfOpen2",
            ),
            (A::Open, r#""Open""#, "brassMuteOpen", "brassMuteOpen"),
            (
                A::DoubleTongue,
                r#""DoubleTongue""#,
                "doubleTongueAbove",
                "doubleTongueBelow",
            ),
            (
                A::TripleTongue,
                r#""TripleTongue""#,
                "tripleTongueAbove",
                "tripleTongueBelow",
            ),
        ] {
            assert_eq!(
                serde_json::to_string(&mark).expect("an articulation serialises"),
                json
            );
            let read: Articulation = serde_json::from_str(json).expect("it reads back");
            assert_eq!(read, mark);
            // A cut note keeps it on the first piece.
            assert!(!mark.follows_the_note(), "{mark:?}");
            assert_eq!(mark.glyph_name(true), above);
            assert_eq!(mark.glyph_name(false), below);
        }
    }

    #[test]
    fn slides_round_trip_and_belong_to_one_end_of_the_note() {
        use Articulation as A;
        use SlideLength::{Long, Medium, Short};
        for (mark, json, glyph, ends) in [
            (A::Scoop, r#""Scoop""#, "brassScoop", false),
            (A::Plop, r#""Plop""#, "brassPlop", false),
            (
                A::Doit(Short),
                r#"{"Doit":"Short"}"#,
                "brassDoitShort",
                true,
            ),
            (
                A::Doit(Medium),
                r#"{"Doit":"Medium"}"#,
                "brassDoitMedium",
                true,
            ),
            (A::Doit(Long), r#"{"Doit":"Long"}"#, "brassDoitLong", true),
            (
                A::Falloff(Short),
                r#"{"Falloff":"Short"}"#,
                "brassFallLipShort",
                true,
            ),
            (
                A::Falloff(Medium),
                r#"{"Falloff":"Medium"}"#,
                "brassFallLipMedium",
                true,
            ),
            (
                A::Falloff(Long),
                r#"{"Falloff":"Long"}"#,
                "brassFallLipLong",
                true,
            ),
        ] {
            assert_eq!(
                serde_json::to_string(&mark).expect("an articulation serialises"),
                json
            );
            let read: Articulation = serde_json::from_str(json).expect("it reads back");
            assert_eq!(read, mark);
            assert!(mark.is_slide(), "{mark:?}");
            assert!(!mark.follows_the_note(), "{mark:?}");
            assert_eq!(mark.ends_the_note(), ends, "{mark:?}");
            assert!(!mark.stands_outside_staff(), "{mark:?}");
            assert_eq!(mark.glyph_name(true), glyph);
            assert_eq!(mark.glyph_name(false), glyph);
        }
        for mark in [
            A::BreathMark(BreathShape::Comma),
            A::Caesura(CaesuraShape::Normal),
        ] {
            assert!(mark.ends_the_note() && !mark.is_slide(), "{mark:?}");
        }
        assert!(!A::Accent.ends_the_note() && !A::Accent.is_slide());
    }

    #[test]
    fn playing_marks_are_technical_as_musicxml_has_them() {
        use Articulation as A;
        // The children of `<technical>` in the MusicXML schema.
        for mark in [
            A::UpBow,
            A::DownBow,
            A::Harmonic,
            A::OpenString,
            A::ThumbPosition,
            A::SnapPizzicato,
            A::Fingernails,
            A::Stopped,
            A::HalfStopped,
            A::Open,
            A::DoubleTongue,
            A::TripleTongue,
        ] {
            assert!(mark.is_technical(), "{mark:?}");
            assert!(mark.stands_outside_staff(), "{mark:?}");
        }
        // The children of `<articulations>`, two of which stand outside the
        // staff all the same.
        for (mark, outside) in [
            (A::Spiccato, false),
            (A::SoftAccent, false),
            (A::Stress, true),
            (A::Unstress, true),
            (A::Staccato, false),
            (A::Accent, false),
        ] {
            assert!(!mark.is_technical(), "{mark:?}");
            assert_eq!(mark.stands_outside_staff(), outside, "{mark:?}");
        }
    }

    #[test]
    fn metronome_and_rehearsal_round_trip() {
        let metronome = DirectionKind::Metronome {
            beat: NoteValue::Quarter,
            dots: 1,
            per_minute: "126".to_string(),
            parentheses: true,
        };
        let rehearsal = DirectionKind::Rehearsal {
            text: "A".to_string(),
            enclosure: Enclosure::Rectangle,
        };
        for (kind, expected) in [
            (
                &metronome,
                r#"{"Metronome":{"beat":"Quarter","dots":1,"per_minute":"126","parentheses":true}}"#,
            ),
            (
                &rehearsal,
                r#"{"Rehearsal":{"text":"A","enclosure":"Rectangle"}}"#,
            ),
        ] {
            let json = serde_json::to_string(kind).expect("a direction kind serialises");
            assert_eq!(json, expected);
            let read: DirectionKind = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(&read, kind);
        }
        // Each field is part of the mark's identity.
        let DirectionKind::Metronome {
            beat,
            dots,
            per_minute,
            parentheses,
        } = metronome.clone()
        else {
            unreachable!()
        };
        for other in [
            DirectionKind::Metronome {
                beat: NoteValue::Half,
                dots,
                per_minute: per_minute.clone(),
                parentheses,
            },
            DirectionKind::Metronome {
                beat,
                dots: 0,
                per_minute: per_minute.clone(),
                parentheses,
            },
            DirectionKind::Metronome {
                beat,
                dots,
                per_minute: "120".to_string(),
                parentheses,
            },
            DirectionKind::Metronome {
                beat,
                dots,
                per_minute,
                parentheses: false,
            },
        ] {
            assert_ne!(other, metronome);
        }
        assert_ne!(
            rehearsal,
            DirectionKind::Rehearsal {
                text: "A".to_string(),
                enclosure: Enclosure::None
            }
        );
        assert_ne!(
            rehearsal,
            DirectionKind::Rehearsal {
                text: "B".to_string(),
                enclosure: Enclosure::Rectangle
            }
        );
    }

    #[test]
    fn line_brackets_round_trip() {
        for (kind, expected) in [
            (
                DirectionKind::BracketStart {
                    number: 1,
                    end: LineEnd::Down,
                    dashed: false,
                },
                r#"{"BracketStart":{"number":1,"end":"Down"}}"#,
            ),
            (
                DirectionKind::BracketStop {
                    number: 2,
                    end: LineEnd::Up,
                },
                r#"{"BracketStop":{"number":2,"end":"Up"}}"#,
            ),
            (
                DirectionKind::BracketStop {
                    number: 1,
                    end: LineEnd::None,
                },
                r#"{"BracketStop":{"number":1,"end":"None"}}"#,
            ),
        ] {
            let json = serde_json::to_string(&kind).expect("a direction kind serialises");
            assert_eq!(json, expected);
            let read: DirectionKind = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(read, kind);
        }
        assert_ne!(
            DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::Up,
                dashed: false,
            },
            DirectionKind::BracketStart {
                number: 1,
                end: LineEnd::Down,
                dashed: false,
            }
        );
    }

    #[test]
    fn a_glissando_kind_round_trips() {
        let kind = SpannerKind::Glissando {
            line: GlissandoLine::Wavy,
        };
        let json = serde_json::to_string(&kind).expect("a spanner kind serialises");
        assert_eq!(json, r#"{"Glissando":{"line":"Wavy"}}"#);
        let read: SpannerKind = serde_json::from_str(&json).expect("it reads back");
        assert_eq!(read, kind);
    }

    #[test]
    fn dashes_round_trip_through_json() {
        for (kind, expected) in [
            (
                DirectionKind::DashesStart { number: 1 },
                r#"{"DashesStart":{"number":1}}"#,
            ),
            (
                DirectionKind::DashesStop { number: 2 },
                r#"{"DashesStop":{"number":2}}"#,
            ),
        ] {
            let json = serde_json::to_string(&kind).expect("a direction kind serialises");
            assert_eq!(json, expected);
            let read: DirectionKind = serde_json::from_str(&json).expect("it reads back");
            assert_eq!(read, kind);
        }
    }

    #[test]
    fn a_direction_keeps_its_moment_shift_and_alignment_through_json() {
        let direction = Direction {
            kind: DirectionKind::Dynamic("p".into()),
            placement: Some(Placement::Below),
            source_height: Some(-40),
            offset: Beats::new(-1, 32),
            shift: -6,
            align: Some(DirectionAlign::Right),
        };
        let json = serde_json::to_string(&direction).expect("a direction serialises");
        let read: Direction = serde_json::from_str(&json).expect("a direction reads back");
        assert_eq!(read, direction);
    }

    #[test]
    fn a_chord_name_round_trips_through_json() {
        let direction = Direction {
            kind: DirectionKind::Harmony(Harmony {
                root: HarmonyNote {
                    step: Step::B,
                    alter: -1,
                },
                kind: ChordKind::MinorSeventh,
                text: None,
                bass: Some(HarmonyNote {
                    step: Step::D,
                    alter: 0,
                }),
                degrees: vec![
                    Degree {
                        value: 9,
                        alter: -1,
                        kind: DegreeKind::Add,
                        printed: true,
                    },
                    Degree {
                        value: 11,
                        alter: 0,
                        kind: DegreeKind::Subtract,
                        printed: false,
                    },
                ],
            }),
            placement: None,
            source_height: None,
            offset: Beats::new(-1, 4),
            shift: 0,
            align: None,
        };
        let json = serde_json::to_string(&direction).expect("a direction serialises");
        let read: Direction = serde_json::from_str(&json).expect("a direction reads back");
        assert_eq!(read, direction);
    }

    #[test]
    fn a_chord_name_reads_with_only_root_and_kind() {
        let json = r#"{"kind":{"Harmony":{"root":{"step":"F"},"kind":"Major"}}}"#;
        let read: Direction = serde_json::from_str(json).expect("a minimal chord name reads back");
        let DirectionKind::Harmony(harmony) = read.kind else {
            panic!("that is a chord name");
        };
        assert_eq!(
            harmony.root,
            HarmonyNote {
                step: Step::F,
                alter: 0,
            }
        );
        assert_eq!(harmony.kind, ChordKind::Major);
        assert_eq!(harmony.text, None);
        assert_eq!(harmony.bass, None);
        assert_eq!(harmony.degrees, vec![]);
        assert_eq!(read.offset, Beats::from_integer(0));
    }

    #[test]
    fn flute_to_b_flat_clarinet_goes_up_a_tone() {
        let clarinet = Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        };
        let by = Transpose::between(None, Some(clarinet)).expect("the parts differ");
        assert_eq!(
            by,
            Transpose {
                chromatic: 2,
                diatonic: 1,
                octave_change: 0,
            }
        );
        let flute = Part::default();
        let clarinet_part = Part {
            transpose: Some(clarinet),
            ..Part::default()
        };
        // F sharp is spelled G sharp, and the two sound alike.
        let written = Pitch::new(Step::F, 1, 4);
        let moved = written.transposed(by, &Key::C_MAJOR);
        assert_eq!(moved, Pitch::new(Step::G, 1, 4));
        assert_eq!(
            Transpose::sounding_quarters(clarinet_part.transpose, moved),
            Transpose::sounding_quarters(flute.transpose, written)
        );
        // And back again.
        assert_eq!(
            Transpose::between(Some(clarinet), None),
            Some(Transpose {
                chromatic: -2,
                diatonic: -1,
                octave_change: 0,
            })
        );
    }

    #[test]
    fn between_equal_parts_is_none() {
        let clarinet = Transpose {
            chromatic: -2,
            diatonic: -1,
            octave_change: 0,
        };
        assert_eq!(Transpose::between(None, None), None);
        assert_eq!(Transpose::between(Some(clarinet), Some(clarinet)), None);
        assert_eq!(Transpose::between(None, Some(Transpose::default())), None);
        // Two ways of writing one transposition: a tone down and an octave
        // down, as one number or as two.
        let as_one = Transpose {
            chromatic: -14,
            diatonic: -8,
            octave_change: 0,
        };
        let as_two = Transpose {
            octave_change: -1,
            ..clarinet
        };
        assert_eq!(Transpose::between(Some(as_one), Some(as_two)), None);
    }

    #[test]
    fn between_moves_an_octave_alone() {
        let guitar = Transpose {
            octave_change: -1,
            ..Transpose::default()
        };
        let by = Transpose::between(None, Some(guitar)).expect("the parts differ");
        let written = Pitch::new(Step::E, -1, 4);
        let moved = written.transposed(by, &Key::C_MAJOR);
        assert_eq!(moved, Pitch::new(Step::E, -1, 5));
        let part = Part {
            transpose: Some(guitar),
            ..Part::default()
        };
        assert_eq!(
            Transpose::sounding_quarters(part.transpose, moved),
            Transpose::sounding_quarters(None, written)
        );
    }

    #[test]
    fn harmony_transposes_like_a_note() {
        let major_second_up = Transpose {
            chromatic: 2,
            diatonic: 1,
            octave_change: 0,
        };
        let b_flat_maj7_over_d = Harmony {
            root: HarmonyNote {
                step: Step::B,
                alter: -1,
            },
            kind: ChordKind::MajorSeventh,
            text: Some("Maj7".to_owned()),
            bass: Some(HarmonyNote {
                step: Step::D,
                alter: 0,
            }),
            degrees: vec![Degree {
                value: 9,
                alter: -1,
                kind: DegreeKind::Add,
                printed: true,
            }],
        };
        let transposed = b_flat_maj7_over_d.transposed(major_second_up);
        assert_eq!(
            transposed.root,
            HarmonyNote {
                step: Step::C,
                alter: 0,
            }
        );
        assert_eq!(
            transposed.bass,
            Some(HarmonyNote {
                step: Step::E,
                alter: 0,
            })
        );
        assert_eq!(transposed.kind, b_flat_maj7_over_d.kind);
        assert_eq!(transposed.text, b_flat_maj7_over_d.text);
        assert_eq!(transposed.degrees, b_flat_maj7_over_d.degrees);

        let minor_third_up = Transpose {
            chromatic: 3,
            diatonic: 2,
            octave_change: 0,
        };
        let f_sharp = HarmonyNote {
            step: Step::F,
            alter: 1,
        };
        assert_eq!(
            f_sharp.transposed(minor_third_up),
            HarmonyNote {
                step: Step::A,
                alter: 0,
            }
        );

        // A diminished second (same pitch class, one letter up) exercises the
        // wrap the other cases land inside ±6 semitones without touching.
        let diminished_second_up = Transpose {
            chromatic: 0,
            diatonic: 1,
            octave_change: 0,
        };
        let b = HarmonyNote {
            step: Step::B,
            alter: 0,
        };
        assert_eq!(
            b.transposed(diminished_second_up),
            HarmonyNote {
                step: Step::C,
                alter: -1,
            }
        );
    }
}
