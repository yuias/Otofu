//! The text form: what each of its lines holds, how that is written and how it
//! is read. `show` makes these types from a score and `new` reads them from a
//! script.

use std::collections::HashMap;
use std::fmt;

use otofu_model::score::{SIGN_WORDS, is_dynamic_name};
use otofu_model::{
    Accidental, Articulation, Barline, Beats, Break, BreathShape, CaesuraShape, Clef, ClefShape,
    Family, GroupSymbol, Instrument, NameLanguage, NoteValue, OrnamentKind, Pitch, QuarterForm,
    SlideLength, Step, TimeSignature, TimeSymbol, Transpose, TupletRatio,
};

use crate::drums;
use crate::finding::Finding;
use crate::place;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Where it starts in the script, counted from 1; 0 for a line that was
    /// not read from one.
    pub number: usize,
    pub statement: Statement,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// `None` takes the text off.
    Header { field: Field, value: Option<String> },
    /// `None` takes the part out.
    Part { id: String, part: Option<PartSpec> },
    /// The parts from `first` to `last`, both among them.
    Group {
        symbol: GroupSymbol,
        first: String,
        last: String,
        name: Option<String>,
    },
    /// The lines below it belong to it.
    Bar {
        bar: BarRef,
        short: bool,
        items: Vec<Item>,
    },
    /// No events: the voice is taken out.
    Voice {
        staff: StaffRef,
        voice: u8,
        events: Vec<Token>,
    },
    /// No syllables: the verse is taken off the voice.
    Lyrics {
        staff: StaffRef,
        voice: u8,
        verse: u8,
        syllables: Vec<Syllable>,
    },
    /// No names: the staff's chord names are taken off.
    Chords {
        staff: StaffRef,
        chords: Vec<ChordName>,
    },
    /// What plays the part from the bar it stands under; `None` takes the
    /// change of instrument there off.
    Instrument {
        part: String,
        switch: Option<SwitchSpec>,
    },
    /// A change of the bars themselves, which only `edit` carries out.
    Verb(Verb),
    /// A line of its own that says nothing to a reader of the script.
    Comment(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verb {
    /// `count` empty bars on one side of `bar`.
    Insert {
        count: u32,
        after: bool,
        bar: BarRef,
    },
    Delete(Bars),
    /// The bars written over those that start at `to`: every staff, or the one
    /// `from` on itself or on `onto`.
    Copy {
        bars: Bars,
        from: Option<StaffRef>,
        to: BarRef,
        onto: Option<StaffRef>,
    },
    /// The metre from the bars on, their music divided again.
    Rebar {
        bars: Bars,
        beats: u8,
        unit: u8,
    },
    Transpose(Transposition),
}

/// What follows `transpose`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transposition {
    /// `None` for `all`.
    pub bars: Option<Bars>,
    /// None named for every staff. A part named without a staff is all of its.
    pub staves: Vec<StaffRef>,
    pub interval: Interval,
    pub with_key: bool,
}

impl Verb {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Insert { .. } => "insert",
            Self::Delete(_) => "delete",
            Self::Copy { .. } => "copy",
            Self::Rebar { .. } => "rebar",
            Self::Transpose(_) => "transpose",
        }
    }
}

/// `5` or `5-8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bars {
    pub first: BarRef,
    pub last: Option<BarRef>,
}

/// As many bars as one `insert` puts in, so that a slip of the hand does not
/// run for ever.
const INSERT_AT_MOST: u32 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Title,
    Subtitle,
    Composer,
    Arranger,
    Lyricist,
    Copyright,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Subtitle => "subtitle",
            Self::Composer => "composer",
            Self::Arranger => "arranger",
            Self::Lyricist => "lyricist",
            Self::Copyright => "copyright",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PartSpec {
    pub name: Option<String>,
    pub items: Vec<PartItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartItem {
    /// One for each staff, from the top.
    Clefs(Vec<Clef>),
    Short(String),
    /// How the part sounds against what is written.
    Sounds(Interval),
    Instrument(Instrument),
    Before(String),
}

/// What an `instrument:` line says, which names the instrument, its
/// transposition or both.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SwitchSpec {
    pub instrument: Option<Instrument>,
    /// From written to sounding, where that is said.
    pub sounds: Option<Interval>,
    /// The short name beside later systems, where that is said: `Some(None)` is
    /// the part's own, written `short=own`, and an empty one prints nothing.
    pub short: Option<Option<String>>,
}

/// An instrument's name as the form writes it, which needs no sign that a
/// keyboard lacks.
pub fn instrument_name(instrument: Instrument) -> String {
    instrument
        .row()
        .name(NameLanguage::English)
        .replace('♭', "b")
}

/// What to say of a name that is no instrument's.
fn no_instrument(name: &str, near: Vec<Instrument>) -> String {
    let near: Vec<String> = near
        .into_iter()
        .map(|held| quoted(&instrument_name(held)))
        .collect();
    format!(
        "there is no instrument {}; the nearest: {}; `otofu instruments` lists them all",
        quoted(name),
        near.join(", ")
    )
}

/// A name as it is compared with those of the instruments.
fn folded(name: &str) -> String {
    name.replace('♭', "b")
        .chars()
        .filter(|held| held.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The instruments `instrument=` takes: all but the plain staves, which are
/// what `clefs=` says.
pub fn instruments() -> impl Iterator<Item = Instrument> {
    Instrument::all()
        .iter()
        .filter(|row| row.family != Family::Staves)
        .map(|row| row.instrument)
}

/// The instrument `name` is: its English name, spaces, signs and capitals
/// aside, or that without the key where one instrument alone is so called, as
/// "Horn". `Err` holds the ones it may have meant.
pub fn instrument_named(name: &str) -> Result<Instrument, Vec<Instrument>> {
    let wanted = folded(name);
    if let Some(found) = instruments().find(|&held| folded(&instrument_name(held)) == wanted) {
        return Ok(found);
    }
    let keyless: Vec<Instrument> = instruments()
        .filter(|&held| {
            instrument_name(held)
                .split_once(" in ")
                .is_some_and(|(base, _)| folded(base) == wanted)
        })
        .collect();
    if let [only] = keyless[..] {
        return Ok(only);
    }
    // What the name of a part would be read as comes first: "Alto Sax", or a
    // name of another language. A "Trumpet" is taken for the B flat one.
    let b_flat = Instrument::ClarinetBFlat.row().transpose;
    let mut near: Vec<Instrument> = Instrument::from_name(name, b_flat).into_iter().collect();
    let holds = |held: &Instrument| {
        let own = folded(&instrument_name(*held));
        !wanted.is_empty() && (own.contains(&wanted) || wanted.contains(&own))
    };
    let read = near.first().copied();
    near.extend(instruments().filter(|held| Some(*held) != read && holds(held)));
    if near.is_empty() {
        near = instruments().collect();
        near.sort_by_key(|&held| edits(&wanted, &folded(&instrument_name(held))));
        near.truncate(3);
    }
    near.truncate(4);
    Err(near)
}

/// How many letters have to be changed, put in or taken out to make `one` into
/// `other`.
fn edits(one: &str, other: &str) -> usize {
    let other: Vec<char> = other.chars().collect();
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (at, letter) in one.chars().enumerate() {
        let mut corner = row[0];
        row[0] = at + 1;
        for (place, &held) in other.iter().enumerate() {
            let changed = corner + usize::from(held != letter);
            corner = row[place + 1];
            row[place + 1] = changed.min(corner + 1).min(row[place] + 1);
        }
    }
    row[other.len()]
}

/// The clefs the form has names for.
pub const CLEFS: [(&str, Clef); 9] = [
    ("treble", Clef::TREBLE),
    ("bass", Clef::BASS),
    ("alto", Clef::ALTO),
    (
        "tenor",
        Clef {
            line: 4,
            ..Clef::ALTO
        },
    ),
    ("percussion", Clef::PERCUSSION),
    ("treble-8", octave(Clef::TREBLE, -1)),
    ("treble+8", octave(Clef::TREBLE, 1)),
    ("bass-8", octave(Clef::BASS, -1)),
    ("bass+8", octave(Clef::BASS, 1)),
];

const fn octave(clef: Clef, octave_change: i8) -> Clef {
    Clef {
        octave_change,
        ..clef
    }
}

pub fn clef_name(clef: Clef) -> Option<&'static str> {
    // Which line a percussion clef sits on changes nothing about the notes.
    if clef.shape == ClefShape::Percussion {
        return Some("percussion");
    }
    CLEFS
        .iter()
        .find(|(_, named)| *named == clef)
        .map(|(name, _)| *name)
}

/// An interval as `-M2`, a major second down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub down: bool,
    /// `P`, `M`, `m`, `A` or `d`.
    pub quality: char,
    pub number: u32,
}

impl Interval {
    /// What `sounds=` says of a part that sounds as written.
    pub const UNISON: Self = Self {
        down: false,
        quality: 'P',
        number: 1,
    };

    /// `None` for a unison, and for an interval that is doubly augmented or
    /// diminished.
    pub fn of(transpose: Transpose) -> Option<Self> {
        let octaves = i32::from(transpose.octave_change);
        let chromatic = i32::from(transpose.chromatic) + 12 * octaves;
        let diatonic = i32::from(transpose.diatonic) + 7 * octaves;
        if (chromatic, diatonic) == (0, 0) {
            return None;
        }
        let down = diatonic < 0 || diatonic == 0 && chromatic < 0;
        let sign = if down { -1 } else { 1 };
        let (chromatic, diatonic) = (chromatic * sign, diatonic * sign);
        let simple = diatonic % 7;
        let major = [0, 2, 4, 5, 7, 9, 11][simple as usize] + 12 * (diatonic / 7);
        let perfect = matches!(simple, 0 | 3 | 4);
        let quality = match (perfect, chromatic - major) {
            (true, 0) => 'P',
            (false, 0) => 'M',
            (false, -1) => 'm',
            (_, 1) => 'A',
            (true, -1) | (false, -2) => 'd',
            _ => return None,
        };
        Some(Self {
            down,
            quality,
            number: diatonic.unsigned_abs() + 1,
        })
    }
}

/// A bar by the number printed on it, or by its position counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BarRef {
    Number(u32),
    Position(usize),
}

impl BarRef {
    fn later(self, by: u8) -> Self {
        match self {
            Self::Number(number) => Self::Number(number.saturating_add(by.into())),
            Self::Position(position) => Self::Position(position.saturating_add(by.into())),
        }
    }
}

/// A staff: `P1`, or `P1.2` for the second staff of a part with several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffRef {
    pub part: String,
    /// Counted from 1.
    pub staff: Option<usize>,
}

/// An item on a bar line.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Counted from 1 in the lower number of the metre. 0 for a sign in words
    /// that was given no beat, which stands at the end of its bar.
    pub beat: Beats,
    pub value: ItemValue,
}

/// `None` takes the item off.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemValue {
    /// The concert key, as sharps, or a negative number of flats.
    Key(i8),
    Time(TimeSignature),
    Tempo(Option<String>),
    Metronome(Option<Metronome>),
    TempoChange(Option<String>),
    Rehearsal(Option<String>),
    Repeat(Option<Repeat>),
    Times(Option<u8>),
    Ending(Option<Vec<u8>>),
    Barline(Option<Barline>),
    /// The score's break before the bar. The text writes no [`Break::Never`].
    Break(Option<Break>),
    Sign(Option<Sign>),
}

impl ItemValue {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Key(_) => "key",
            Self::Time(_) => "time",
            Self::Tempo(_) => "tempo",
            Self::Metronome(_) => "metronome",
            Self::TempoChange(_) => "tempo-change",
            Self::Rehearsal(_) => "rehearsal",
            Self::Repeat(_) => "repeat",
            Self::Times(_) => "times",
            Self::Ending(_) => "ending",
            Self::Barline(_) => "line",
            Self::Break(_) => "break",
            Self::Sign(_) => "sign",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metronome {
    pub beat: NoteValue,
    pub dots: u8,
    pub per_minute: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Start,
    End,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Segno,
    Coda,
    ToCoda,
    Fine,
    DcFine,
    DcCoda,
    DsFine,
    DsCoda,
}

impl Sign {
    pub const ALL: [Self; 8] = [
        Self::Segno,
        Self::Coda,
        Self::ToCoda,
        Self::Fine,
        Self::DcFine,
        Self::DcCoda,
        Self::DsFine,
        Self::DsCoda,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Segno => "segno",
            Self::Coda => "coda",
            Self::ToCoda => "to-coda",
            Self::Fine => "fine",
            Self::DcFine => "dc-fine",
            Self::DcCoda => "dc-coda",
            Self::DsFine => "ds-fine",
            Self::DsCoda => "ds-coda",
        }
    }

    /// The bold words that stand for the sign, where it is not a symbol.
    pub fn words(self) -> Option<&'static str> {
        match self {
            Self::Segno | Self::Coda => None,
            Self::ToCoda => Some(SIGN_WORDS[0]),
            Self::Fine => Some(SIGN_WORDS[1]),
            Self::DcFine => Some(SIGN_WORDS[2]),
            Self::DcCoda => Some(SIGN_WORDS[3]),
            Self::DsFine => Some(SIGN_WORDS[4]),
            Self::DsCoda => Some(SIGN_WORDS[5]),
        }
    }
}

/// One thing on a voice line.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Event(Event),
    /// `actual` notes in the time of `normal`.
    Tuplet {
        ratio: TupletRatio,
        events: Vec<Token>,
    },
    /// The clef that holds from here on.
    Clef(Clef),
}

/// A note, a chord or a rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub graces: Vec<GraceGroup>,
    pub body: Body,
    /// `None`: that of the note or rest before it on the line.
    pub length: Option<Length>,
    pub marks: Vec<Mark>,
}

/// Grace notes within one pair of braces.
#[derive(Debug, Clone, PartialEq)]
pub struct GraceGroup {
    pub slash: bool,
    /// Their values carry among them alone.
    pub notes: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// One head is a note, several are a chord.
    Notes(Vec<Head>),
    /// `r`, a printed rest.
    Rest,
    /// `s`, a rest that is not printed.
    Space,
    /// `x`, an event the form has no token for.
    Unwritable,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    /// Of a drum, the place on the staff it is written at.
    pub pitch: Pitch,
    /// The General MIDI key of a drum named in place of a pitch.
    pub drum: Option<u8>,
    /// The sign a quarter tone is spelt by, of which a pitch has more than one.
    /// `None` for a semitone, whose sign follows from its pitch.
    pub sign_named: Option<Accidental>,
    pub sign: SignMark,
    /// A tie on this pitch alone, within a chord.
    pub tie: bool,
}

/// What is printed in front of a note beyond the sign it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignMark {
    #[default]
    Needed,
    /// `?`: a sign in brackets.
    Bracketed,
    /// `=`: a sign that is not needed.
    Printed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Value {
        value: NoteValue,
        dots: u8,
    },
    /// As long as its bar.
    Bar,
    /// A length in whole notes that no value has.
    Exact(Beats),
}

pub fn value_name(value: NoteValue) -> Option<&'static str> {
    Some(match value {
        NoteValue::Maxima => return None,
        NoteValue::Longa => "long",
        NoteValue::Breve => "breve",
        NoteValue::Whole => "1",
        NoteValue::Half => "2",
        NoteValue::Quarter => "4",
        NoteValue::Eighth => "8",
        NoteValue::Sixteenth => "16",
        NoteValue::ThirtySecond => "32",
        NoteValue::SixtyFourth => "64",
        NoteValue::HundredTwentyEighth => "128",
        NoteValue::TwoHundredFiftySixth => "256",
    })
}

/// The ratio a tuplet written with one number stands for.
pub fn usual_ratio(actual: u16) -> Option<TupletRatio> {
    let normal = match actual {
        2 => 3,
        3 => 2,
        4 => 3,
        5..=7 => 4,
        _ => return None,
    };
    Some(TupletRatio::new(actual, normal))
}

/// A mark written after a note or a rest.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Tie,
    SlurEnd,
    SlurStart,
    Start(LineKind),
    /// `after` ends a hairpin or a pedal where the note ends rather than where
    /// it starts.
    End {
        line: LineKind,
        after: bool,
    },
    PedalChange,
    Dynamic(String),
    Articulation(Articulation),
    Ornament(OrnamentKind),
    Fermata,
    Arpeggio,
    Tremolo(u8),
    /// Italic words.
    Text(String),
    /// Upright words.
    Tech(String),
    /// From the lowest note up; an empty one is a note without a finger.
    Finger(Vec<String>),
    /// The staff of the part it is drawn on, counted from 1.
    Staff(usize),
}

/// A line from one note to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum LineKind {
    Cresc,
    Dim,
    Pedal,
    /// Octaves the notes are drawn nearer the staff: 1 is 8va, -1 is 8vb.
    Octave(i8),
}

impl LineKind {
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::Cresc => "cresc",
            Self::Dim => "dim",
            Self::Pedal => "ped",
            Self::Octave(1) => "8va",
            Self::Octave(-1) => "8vb",
            Self::Octave(2) => "15ma",
            Self::Octave(-2) => "15mb",
            Self::Octave(_) => return None,
        })
    }
}

/// The articulations the form has names for. A breath or a caesura of another
/// shape has none.
pub const ARTICULATIONS: [(&str, Articulation); 31] = [
    ("staccato", Articulation::Staccato),
    ("staccatissimo", Articulation::Staccatissimo),
    ("accent", Articulation::Accent),
    ("marcato", Articulation::Marcato),
    ("tenuto", Articulation::Tenuto),
    ("spiccato", Articulation::Spiccato),
    ("soft-accent", Articulation::SoftAccent),
    ("stress", Articulation::Stress),
    ("unstress", Articulation::Unstress),
    ("up-bow", Articulation::UpBow),
    ("down-bow", Articulation::DownBow),
    ("harmonic", Articulation::Harmonic),
    ("open-string", Articulation::OpenString),
    ("thumb-position", Articulation::ThumbPosition),
    ("snap-pizzicato", Articulation::SnapPizzicato),
    ("fingernails", Articulation::Fingernails),
    ("stopped", Articulation::Stopped),
    ("half-muted", Articulation::HalfStopped),
    ("open", Articulation::Open),
    ("double-tongue", Articulation::DoubleTongue),
    ("triple-tongue", Articulation::TripleTongue),
    ("scoop", Articulation::Scoop),
    ("plop", Articulation::Plop),
    ("doit", Articulation::Doit(SlideLength::Short)),
    ("doit-medium", Articulation::Doit(SlideLength::Medium)),
    ("doit-long", Articulation::Doit(SlideLength::Long)),
    ("falloff", Articulation::Falloff(SlideLength::Short)),
    ("falloff-medium", Articulation::Falloff(SlideLength::Medium)),
    ("falloff-long", Articulation::Falloff(SlideLength::Long)),
    ("breath", Articulation::BreathMark(BreathShape::Comma)),
    ("caesura", Articulation::Caesura(CaesuraShape::Normal)),
];

pub const ORNAMENTS: [(&str, OrnamentKind); 5] = [
    ("trill", OrnamentKind::Trill),
    ("mordent", OrnamentKind::Mordent),
    ("inverted-mordent", OrnamentKind::InvertedMordent),
    ("turn", OrnamentKind::Turn),
    ("inverted-turn", OrnamentKind::InvertedTurn),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Syllable {
    Text {
        text: String,
        /// The word goes on.
        hyphen: bool,
    },
    /// `_`: the syllable before is held.
    Held,
    /// `*`: nothing.
    Nothing,
}

/// A chord name and the beat it stands on.
#[derive(Debug, Clone, PartialEq)]
pub struct ChordName {
    pub name: String,
    pub beat: Beats,
}

/// What stands between the letter and the octave for each sign of a quarter
/// tone.
const QUARTER_SIGNS: [(&str, Accidental); 10] = [
    ("q#", Accidental::QuarterSharp),
    ("tq#", Accidental::ThreeQuarterSharp),
    ("qb", Accidental::QuarterFlat),
    ("tqb", Accidental::ThreeQuarterFlat),
    ("n^", Accidental::NaturalUp),
    ("nv", Accidental::NaturalDown),
    ("#^", Accidental::SharpUp),
    ("#v", Accidental::SharpDown),
    ("b^", Accidental::FlatUp),
    ("bv", Accidental::FlatDown),
];

/// The sign a quarter tone at `pitch` is spelt by: `printed` where that spells
/// it, else that of `form`. `None` for a semitone.
pub(crate) fn named_sign(
    pitch: Pitch,
    printed: Option<Accidental>,
    form: QuarterForm,
) -> Option<Accidental> {
    if pitch.alter_quarters % 2 == 0 {
        return None;
    }
    printed
        .filter(|sign| sign.quarters() == pitch.alter_quarters)
        .or_else(|| Accidental::of_quarters(pitch.alter_quarters, form))
}

/// A pitch as the form writes it: `F#4`, `Bb3`, `Cq#4`. A quarter tone takes
/// the token of `sign` where that spells it, else of the default form.
pub(crate) fn signed_name(pitch: Pitch, sign: Option<Accidental>) -> String {
    let sign = match pitch.alter_quarters {
        -4 => "bb",
        -2 => "b",
        0 => "",
        2 => "#",
        4 => "##",
        _ => named_sign(pitch, sign, QuarterForm::default())
            .and_then(|sign| QUARTER_SIGNS.iter().find(|(_, held)| *held == sign))
            .map_or(" (past a double sharp or flat)", |&(written, _)| written),
    };
    format!("{}{sign}{}", pitch.step.as_str(), pitch.octave)
}

/// A string in quotes, a quote inside it written twice. It may run over
/// several lines, since the form has no escapes.
pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

impl fmt::Display for Script {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for line in &self.lines {
            writeln!(out, "{}", line.statement)?;
        }
        Ok(())
    }
}

/// `items` after a colon, or `-` for none.
fn listed(out: &mut fmt::Formatter<'_>, items: &[impl fmt::Display]) -> fmt::Result {
    out.write_str(":")?;
    if items.is_empty() {
        return out.write_str(" -");
    }
    items.iter().try_for_each(|item| write!(out, " {item}"))
}

fn voice_suffix(out: &mut fmt::Formatter<'_>, voice: u8) -> fmt::Result {
    match voice {
        1 => Ok(()),
        _ => write!(out, "v{voice}"),
    }
}

impl fmt::Display for Statement {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Header { field, value } => match value {
                Some(value) => write!(out, "{} {}", field.name(), quoted(value)),
                None => write!(out, "{} none", field.name()),
            },
            Self::Part { id, part } => {
                write!(out, "part {id}")?;
                let Some(part) = part else {
                    return out.write_str(" none");
                };
                if let Some(name) = &part.name {
                    write!(out, " {}", quoted(name))?;
                }
                part.items
                    .iter()
                    .try_for_each(|item| write!(out, " {item}"))
            }
            Self::Group {
                symbol,
                first,
                last,
                name,
            } => {
                let symbol = match symbol {
                    GroupSymbol::Brace => "brace",
                    GroupSymbol::Line => "line",
                    GroupSymbol::Bracket | GroupSymbol::None => "bracket",
                };
                write!(out, "group {symbol} {first}-{last}")?;
                match name {
                    Some(name) => write!(out, " {}", quoted(name)),
                    None => Ok(()),
                }
            }
            Self::Bar { bar, short, items } => {
                write!(out, "bar {bar}")?;
                if *short {
                    out.write_str(" short")?;
                }
                items.iter().try_for_each(|item| write!(out, " {item}"))
            }
            Self::Voice {
                staff,
                voice,
                events,
            } => {
                write!(out, "{staff}")?;
                voice_suffix(out, *voice)?;
                listed(out, events)
            }
            Self::Lyrics {
                staff,
                voice,
                verse,
                syllables,
            } => {
                write!(out, "{staff}")?;
                voice_suffix(out, *voice)?;
                out.write_str(" lyrics")?;
                if *verse != 1 {
                    write!(out, "{verse}")?;
                }
                listed(out, syllables)
            }
            Self::Chords { staff, chords } => {
                write!(out, "{staff} chords")?;
                listed(out, chords)
            }
            Self::Instrument { part, switch } => {
                write!(out, "{part} instrument:")?;
                let Some(switch) = switch else {
                    return out.write_str(" -");
                };
                if let Some(instrument) = switch.instrument {
                    write!(out, " {}", quoted(&instrument_name(instrument)))?;
                }
                if let Some(interval) = switch.sounds {
                    write!(out, " sounds={interval}")?;
                }
                match &switch.short {
                    Some(Some(short)) => write!(out, " short={}", quoted(short)),
                    Some(None) => out.write_str(" short=own"),
                    None => Ok(()),
                }
            }
            Self::Verb(verb) => verb.fmt(out),
            Self::Comment(text) => write!(out, "% {text}"),
        }
    }
}

impl fmt::Display for Verb {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.word())?;
        match self {
            Self::Insert { count, after, bar } => {
                let side = if *after { "after" } else { "before" };
                write!(out, " {count} {side} {bar}")
            }
            Self::Delete(bars) => write!(out, " {bars}"),
            Self::Copy {
                bars,
                from,
                to,
                onto,
            } => {
                write!(out, " {bars}")?;
                if let Some(from) = from {
                    write!(out, " {from}")?;
                }
                write!(out, " to {to}")?;
                match onto {
                    Some(onto) => write!(out, " {onto}"),
                    None => Ok(()),
                }
            }
            Self::Rebar { bars, beats, unit } => write!(out, " {bars} {beats}/{unit}"),
            Self::Transpose(said) => {
                match said.bars {
                    Some(bars) => write!(out, " {bars}")?,
                    None => out.write_str(" all")?,
                }
                for staff in &said.staves {
                    write!(out, " {staff}")?;
                }
                write!(out, " {}", said.interval)?;
                match said.with_key {
                    true => out.write_str(" with-key"),
                    false => Ok(()),
                }
            }
        }
    }
}

impl fmt::Display for Bars {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.first.fmt(out)?;
        match self.last {
            Some(last) => write!(out, "-{last}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for PartItem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Clefs(clefs) => {
                // A clef without a name is written as treble; `show` says so.
                let names: Vec<&str> = clefs
                    .iter()
                    .map(|&clef| clef_name(clef).unwrap_or("treble"))
                    .collect();
                write!(out, "clefs={}", names.join(","))
            }
            Self::Short(short) => write!(out, "short={}", quoted(short)),
            Self::Sounds(interval) => write!(out, "sounds={interval}"),
            Self::Instrument(instrument) => {
                write!(out, "instrument={}", quoted(&instrument_name(*instrument)))
            }
            Self::Before(id) => write!(out, "before={id}"),
        }
    }
}

impl fmt::Display for Interval {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.down { '-' } else { '+' };
        write!(out, "{sign}{}{}", self.quality, self.number)
    }
}

impl fmt::Display for BarRef {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(out, "{number}"),
            Self::Position(position) => write!(out, "#{position}"),
        }
    }
}

impl fmt::Display for StaffRef {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.part)?;
        match self.staff {
            Some(staff) => write!(out, ".{staff}"),
            None => Ok(()),
        }
    }
}

impl fmt::Display for Item {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.value.word())?;
        // Left out, the beat of a sign in words means the end of the bar, so
        // one at the start has to say so.
        let at_the_start = self.beat == Beats::from_integer(1);
        let in_words = matches!(self.value, ItemValue::Sign(Some(sign)) if sign.words().is_some());
        if self.beat != Beats::from_integer(0) && (!at_the_start || in_words) {
            write!(out, "@{}", place::beat_number(self.beat))?;
        }
        out.write_str("=")?;
        let text = |text: &Option<String>| text.as_deref().map(quoted);
        let value = match &self.value {
            ItemValue::Key(fifths) => Some(match fifths {
                0 => "C".to_string(),
                1.. => format!("{fifths}#"),
                _ => format!("{}b", fifths.unsigned_abs()),
            }),
            ItemValue::Time(time) => Some(metre(time)),
            ItemValue::Tempo(words)
            | ItemValue::TempoChange(words)
            | ItemValue::Rehearsal(words) => text(words),
            ItemValue::Metronome(mark) => mark.as_ref().map(|mark| {
                let beat = value_name(mark.beat).unwrap_or("4");
                let dots = ".".repeat(usize::from(mark.dots));
                let written = format!("{beat}{dots}:{}", mark.per_minute);
                match mark
                    .per_minute
                    .contains(|c: char| c.is_whitespace() || matches!(c, '"' | '%'))
                {
                    true => quoted(&written),
                    false => written,
                }
            }),
            ItemValue::Repeat(repeat) => repeat.map(|repeat| {
                match repeat {
                    Repeat::Start => "start",
                    Repeat::End => "end",
                    Repeat::Both => "both",
                }
                .to_string()
            }),
            ItemValue::Times(times) => times.map(|times| times.to_string()),
            ItemValue::Ending(numbers) => numbers.as_ref().map(|numbers| {
                let numbers: Vec<String> = numbers.iter().map(u8::to_string).collect();
                numbers.join(",")
            }),
            ItemValue::Barline(barline) => barline.map(|barline| {
                match barline {
                    Barline::Double => "double",
                    Barline::Final => "final",
                    _ => "regular",
                }
                .to_string()
            }),
            ItemValue::Break(held) => held.map(|held| {
                match held {
                    Break::Page => "page",
                    _ => "system",
                }
                .to_string()
            }),
            ItemValue::Sign(sign) => sign.map(|sign| sign.name().to_string()),
        };
        out.write_str(value.as_deref().unwrap_or("none"))
    }
}

/// A metre as the form writes it: `3/4`, `3+2/8`, `common`, `cut`, `free`.
pub fn metre(time: &TimeSignature) -> String {
    if !time.is_printed() {
        return "free".to_string();
    }
    match (time.symbol(), time.groups(), time.beat_type()) {
        (TimeSymbol::Common, [4], 4) => "common".to_string(),
        (TimeSymbol::Cut, [2], 2) => "cut".to_string(),
        (_, groups, beat_type) => {
            let groups: Vec<String> = groups.iter().map(u8::to_string).collect();
            format!("{}/{beat_type}", groups.join("+"))
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event(event) => event.fmt(out),
            Self::Tuplet { ratio, events } => {
                write!(out, "{}", ratio.actual)?;
                if usual_ratio(ratio.actual) != Some(*ratio) {
                    write!(out, ":{}", ratio.normal)?;
                }
                out.write_str("{")?;
                spaced(out, events)?;
                out.write_str("}")
            }
            Self::Clef(clef) => write!(out, "clef={}", clef_name(*clef).unwrap_or("treble")),
        }
    }
}

fn spaced(out: &mut fmt::Formatter<'_>, items: &[impl fmt::Display]) -> fmt::Result {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.write_str(" ")?;
        }
        item.fmt(out)?;
    }
    Ok(())
}

impl fmt::Display for Event {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for group in &self.graces {
            out.write_str(if group.slash { "slash{" } else { "grace{" })?;
            spaced(out, &group.notes)?;
            out.write_str("} ")?;
        }
        match &self.body {
            Body::Notes(heads) => match heads.as_slice() {
                [head] => head.fmt(out)?,
                heads => {
                    out.write_str("[")?;
                    spaced(out, heads)?;
                    out.write_str("]")?;
                }
            },
            Body::Rest => out.write_str("r")?,
            Body::Space => out.write_str("s")?,
            Body::Unwritable => out.write_str("x")?,
        }
        if let Some(length) = self.length {
            write!(out, "/{length}")?;
        }
        self.marks.iter().try_for_each(|mark| mark.fmt(out))
    }
}

impl fmt::Display for Head {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.drum.and_then(drums::name) {
            Some(name) => out.write_str(name)?,
            None => out.write_str(&signed_name(self.pitch, self.sign_named))?,
        }
        if self.tie {
            out.write_str("~")?;
        }
        out.write_str(match self.sign {
            SignMark::Needed => "",
            SignMark::Bracketed => "?",
            SignMark::Printed => "=",
        })
    }
}

impl fmt::Display for Length {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value { value, dots } => {
                out.write_str(value_name(*value).unwrap_or("long"))?;
                out.write_str(&".".repeat(usize::from(*dots)))
            }
            Self::Bar => out.write_str("bar"),
            Self::Exact(length) => write!(out, "{}/{}", length.numer(), length.denom()),
        }
    }
}

impl fmt::Display for Mark {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tie => out.write_str("~"),
            Self::SlurEnd => out.write_str(")"),
            Self::SlurStart => out.write_str("("),
            Self::Start(line) => write!(out, "!{}", line.name().unwrap_or("8va")),
            Self::End { line, after } => {
                write!(out, "!{}-end", line.name().unwrap_or("8va"))?;
                match after {
                    true => out.write_str("=after"),
                    false => Ok(()),
                }
            }
            Self::PedalChange => out.write_str("!ped-change"),
            Self::Dynamic(name) => write!(out, "!{name}"),
            Self::Articulation(articulation) => {
                let name = ARTICULATIONS
                    .iter()
                    .find(|(_, named)| named == articulation)
                    .map_or("accent", |(name, _)| name);
                write!(out, "!{name}")
            }
            Self::Ornament(ornament) => {
                let name = ORNAMENTS
                    .iter()
                    .find(|(_, named)| named == ornament)
                    .map_or("turn", |(name, _)| name);
                write!(out, "!{name}")
            }
            Self::Fermata => out.write_str("!fermata"),
            Self::Arpeggio => out.write_str("!arpeggio"),
            Self::Tremolo(strokes) => write!(out, "!tremolo={strokes}"),
            Self::Text(text) => write!(out, "!text{}", quoted(text)),
            Self::Tech(text) => write!(out, "!tech{}", quoted(text)),
            Self::Finger(fingers) => write!(out, "!finger={}", fingers.join(",")),
            Self::Staff(staff) => write!(out, "!staff={staff}"),
        }
    }
}

impl fmt::Display for Syllable {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text { text, hyphen } => {
                // What would be read as something other than these letters.
                let quote = matches!(text.as_str(), "" | "_" | "*" | "-")
                    || text.starts_with('%')
                    || text.ends_with('-')
                    || text.contains(['"', '~'])
                    || text.contains(|c: char| c.is_whitespace() && c != ' ');
                match quote {
                    true => out.write_str(&quoted(text))?,
                    false => out.write_str(&text.replace(' ', "~"))?,
                }
                match hyphen {
                    true => out.write_str("-"),
                    false => Ok(()),
                }
            }
            Self::Held => out.write_str("_"),
            Self::Nothing => out.write_str("*"),
        }
    }
}

impl fmt::Display for ChordName {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let quote = self.name.starts_with('%')
            || self
                .name
                .contains(|c: char| c.is_whitespace() || matches!(c, '"' | '@'));
        match quote {
            true => out.write_str(&quoted(&self.name))?,
            false => out.write_str(&self.name)?,
        }
        write!(out, "@{}", place::beat_number(self.beat))
    }
}

/// Reads a script. Every error it has is given, not the first alone.
pub fn parse(text: &str) -> Result<Script, Vec<Finding>> {
    let read = read(text);
    match read.faults.is_empty() {
        true => Ok(read.script),
        false => Err(finish(read.faults, &read.script)),
    }
}

/// What could be read of a script, and what could not.
pub(crate) struct Read {
    /// A line with an error holds what was read of it.
    pub script: Script,
    pub faults: Vec<Fault>,
}

/// An error whose beat is still to be worked out, which takes the metre.
pub(crate) struct Fault {
    pub finding: Finding,
    /// In whole notes from the start of the bar.
    pub onset: Option<Beats>,
    /// The metre of the bars from this line on is not known.
    pub metre: bool,
}

/// The findings of `faults`, their beats counted in the metre `script` has at
/// their lines.
pub(crate) fn finish(faults: Vec<Fault>, script: &Script) -> Vec<Finding> {
    faults
        .into_iter()
        .map(|fault| {
            let mut finding = fault.finding;
            if let Some(onset) = fault.onset {
                let time = script
                    .lines
                    .iter()
                    .take_while(|line| Some(line.number) <= finding.line)
                    .filter_map(|line| match &line.statement {
                        Statement::Bar { items, .. } => {
                            items.iter().find_map(|item| match &item.value {
                                ItemValue::Time(time) => Some(time.clone()),
                                _ => None,
                            })
                        }
                        _ => None,
                    })
                    .last()
                    .unwrap_or_else(|| TimeSignature::new(4, 4));
                finding.beat = Some(place::beat(onset, &time));
            }
            finding
        })
        .collect()
}

pub(crate) fn read(text: &str) -> Read {
    let mut reader = Reader {
        lines: Vec::new(),
        faults: Vec::new(),
        line: 0,
        bar: None,
        staff: None,
        onset: None,
        value: None,
        naming: None,
        named: HashMap::new(),
        twice: None,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let (lines, unclosed) = logical_lines(&text);
    for (number, content, comment) in lines {
        reader.line = number;
        reader.staff = None;
        reader.onset = None;
        let content = content.trim();
        if unclosed.contains(&number) {
            // Read as if the quote were closed at its end, so that what the
            // line declares is there for the lines below. The quote alone is
            // reported.
            let said = reader.faults.len();
            reader.statement(&format!("{content}\""));
            reader.faults.truncate(said);
            reader.fault(
                "string-open",
                "a quote opened on this line is never closed; a string stands between two, as \
                 \"Piano\", and a quote inside one is written twice",
            );
            continue;
        }
        if content.is_empty() {
            if let Some(comment) = comment {
                reader.push(Statement::Comment(comment.trim().to_string()));
            }
            continue;
        }
        reader.statement(content);
    }
    reader.settle(None);
    Read {
        script: Script {
            lines: reader.lines,
        },
        faults: reader.faults,
    }
}

/// A line of a script, its number, and apart from it its comment. A string may
/// run over several of the text's lines, which then are one.
type Logical = (usize, String, Option<String>);

/// The lines of `text`, and the numbers of those that open a string nothing
/// closes.
fn logical_lines(text: &str) -> (Vec<Logical>, Vec<usize>) {
    let (mut lines, open) = split_lines(text, 1);
    let Some(open) = open else {
        return (lines, Vec::new());
    };
    // The string has taken in all that follows. It is taken to end with its
    // line instead, so that the lines after it are still read.
    if let Some((_, content, _)) = lines.last_mut() {
        content.truncate(content.find('\n').unwrap_or(content.len()));
    }
    let past = text.split_inclusive('\n').take(open).map(str::len).sum();
    let (rest, again) = split_lines(&text[past..], open + 1);
    if past < text.len() {
        lines.extend(rest);
    }
    (lines, std::iter::once(open).chain(again).collect())
}

/// The lines of `text`, the first of which is numbered `first`, and the number
/// of the one that opens a string nothing closes.
fn split_lines(text: &str, first: usize) -> (Vec<Logical>, Option<usize>) {
    let mut lines = Vec::new();
    let (mut content, mut comment) = (String::new(), None);
    let (mut number, mut start) = (first, first);
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            '\n' => {
                number += 1;
                if quoted {
                    content.push(next);
                    continue;
                }
                lines.push((start, std::mem::take(&mut content), comment.take()));
                start = number;
            }
            '%' if !quoted && content.chars().next_back().is_none_or(char::is_whitespace) => {
                let mut said = String::new();
                while let Some(next) = chars.next_if(|&next| next != '\n') {
                    said.push(next);
                }
                comment = Some(said);
            }
            _ => {
                quoted ^= next == '"';
                content.push(next);
            }
        }
    }
    lines.push((start, content, comment));
    (lines, quoted.then_some(start))
}

/// What is left to read of a line.
struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn new(rest: &'a str) -> Self {
        Self { rest }
    }

    fn spaces(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    /// Whether nothing is left, or what is left does not belong to the token
    /// just read.
    fn at_end_of_token(&self) -> bool {
        self.peek()
            .is_none_or(|next| next.is_whitespace() || next == '}')
    }

    fn eat(&mut self, wanted: &str) -> bool {
        match self.rest.strip_prefix(wanted) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// What comes before the first character `ends` says yes to outside quotes.
    fn until(&mut self, ends: impl Fn(char) -> bool) -> &'a str {
        let mut quoted = false;
        let end = self
            .rest
            .char_indices()
            .find(|&(_, next)| {
                if !quoted && ends(next) {
                    return true;
                }
                quoted ^= next == '"';
                false
            })
            .map_or(self.rest.len(), |(at, _)| at);
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    fn word(&mut self) -> &'a str {
        self.spaces();
        self.until(char::is_whitespace)
    }

    /// The `=` after a word, and whether spaces stand around it, which the
    /// form has none of. `None` where no `=` follows.
    fn equals(&mut self) -> Option<bool> {
        let word = self.rest;
        self.spaces();
        let before = self.rest.len() != word.len();
        if !self.eat("=") {
            self.rest = word;
            return None;
        }
        let after = self.rest;
        self.spaces();
        let gap = self.rest.len() != after.len() && !self.rest.is_empty();
        // What follows the gap may be the next item rather than this value.
        let value = self.rest.split_whitespace().next().unwrap_or_default();
        if gap && !value.starts_with('"') && value.contains('=') {
            self.rest = after;
            return Some(before);
        }
        Some(before || gap)
    }

    /// What stands in curly quotes here, or the one word after an opening one
    /// that is never closed, so that it can be shown in straight quotes.
    fn curly(&mut self) -> Option<String> {
        let rest = self.rest.strip_prefix(['“', '”', '„', '＂'])?;
        Some(match rest.split_once(['”', '“', '＂']) {
            Some((text, after)) => {
                self.rest = after;
                text.to_string()
            }
            None => {
                self.rest = rest;
                self.until(char::is_whitespace).to_string()
            }
        })
    }

    /// The string that starts here; `None` where none does or it is not closed.
    fn string(&mut self) -> Option<String> {
        let mut rest = self.rest.strip_prefix('"')?;
        let mut text = String::new();
        loop {
            let at = rest.find('"')?;
            text.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            match rest.strip_prefix('"') {
                Some(after) => {
                    text.push('"');
                    rest = after;
                }
                None => {
                    self.rest = rest;
                    return Some(text);
                }
            }
        }
    }
}

const HEADERS: [Field; 6] = [
    Field::Title,
    Field::Subtitle,
    Field::Composer,
    Field::Arranger,
    Field::Lyricist,
    Field::Copyright,
];

/// What to say of a string that was given curly quotes, `written` being what
/// goes before it on its line.
fn straight_quotes(written: &str, text: &str) -> String {
    format!(
        "curly quotes do not make a string; write straight ones: {written}{}",
        quoted(text)
    )
}

const VERBS: [&str; 5] = ["insert", "delete", "copy", "rebar", "transpose"];

const NOTES_ARE: &str = "notes are C D E F G A B with an octave: B4, Bb4";

/// Words for a change of a score that are no verbs, each with what does it.
const NOT_VERBS: [(&str, &str); 4] = [
    (
        "add",
        "insert 2 after 4 puts in empty bars, part P2 \"Cello\" a part",
    ),
    ("remove", "delete 9-10 takes bars out, part P1 none a part"),
    ("move", "copy 1-4 to 9, then delete 1-4"),
    (
        "duplicate",
        "copy 1-4 to 9 writes bars 1 to 4 again from bar 9",
    ),
];

/// The number on a line that opens with `Bar` or `measure` for `bar`, and the
/// line from it on.
fn bar_spelt_otherwise(content: &str) -> Option<(BarRef, String)> {
    let (word, rest) = content.split_once(char::is_whitespace)?;
    let name = word.trim_end_matches(':').to_ascii_lowercase();
    if word == "bar" || !matches!(name.as_str(), "bar" | "measure") {
        return None;
    }
    let mut cursor = Cursor::new(rest);
    let number = cursor.word().trim_end_matches(':');
    Some((bar_of(number)?, format!("{number}{}", cursor.rest)))
}

/// What is wrong with the words after `transpose`, where more can be said than
/// how the verb is written.
fn transposition_fault(words: &[&str]) -> Option<String> {
    const MINUS: [char; 3] = ['−', '–', '—'];
    if let Some(word) = words.iter().find(|word| word.starts_with(MINUS)) {
        return Some(format!(
            "write the minus as a plain -: {}",
            word.replace(MINUS, "-")
        ));
    }
    if words.windows(2).any(|pair| pair == ["with", "key"])
        || words
            .iter()
            .any(|&word| matches!(word, "with-keys" | "withkey" | "with_key"))
    {
        return Some("with-key is one word".to_string());
    }
    let interval = words.iter().rfind(|&&word| word != "with-key")?;
    let unsigned = interval.strip_prefix(['+', '-']);
    let bare = unsigned.unwrap_or(interval);
    let quality = bare.chars().next()?;
    if let Ok(number) = bare[quality.len_utf8()..].parse::<u32>()
        && matches!(quality, 'P' | 'M' | 'm' | 'A' | 'd')
        && number > 0
    {
        if unsigned.is_none() {
            // A word such as P1 is a part's id rather than an interval.
            let signed = words.iter().any(|word| word.starts_with(['+', '-']));
            return (quality != 'P' && !signed)
                .then(|| format!("an interval says which way: -{bare} or +{bare}"));
        }
        let perfect = matches!((number - 1) % 7, 0 | 3 | 4);
        let sign = &interval[..1];
        if perfect && matches!(quality, 'M' | 'm') {
            return Some(format!(
                "there is no {bare}: fourths, fifths and octaves are P, as {sign}P{number}, the \
                 others M or m"
            ));
        }
        if !perfect && quality == 'P' {
            return Some(format!(
                "there is no {bare}: fourths, fifths and octaves are P, the others M or m, as \
                 {sign}M{number}"
            ));
        }
    }
    if let [staff, "all", rest @ ..] = words {
        return Some(format!(
            "the bars or all come first: transpose all {staff} {}",
            rest.join(" ")
        ));
    }
    None
}

/// What a word meant as a note or a rest, and spelt otherwise, should be.
fn slip(token: &str) -> Option<String> {
    let name = token.split(['/', '!', '~', '(', ')', ']', ',']).next()?;
    if matches!(name, "R" | "z" | "Z" | "rest") {
        return Some(format!("\"{name}\" is not a note; a rest is r: r/4"));
    }
    let mut chars = name.chars();
    let written = chars.next()?.to_ascii_uppercase();
    if !('A'..='H').contains(&written) {
        return None;
    }
    let rest = chars.as_str();
    let (sign, octave) = rest.split_at(
        rest.find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len()),
    );
    if octave.len() > 1 || !octave.bytes().all(|next| next.is_ascii_digit()) {
        return None;
    }
    let octave = if octave.is_empty() { "4" } else { octave };
    // What German calls H.
    let letter = if written == 'H' { 'B' } else { written };
    let (sign, rule) = match sign {
        "" if written == 'H' => ("", "there is no H, B is meant"),
        "is" | "♯" | "sharp" => ("#", "a sharp is written #"),
        "es" | "♭" | "flat" => ("b", "a flat is written b"),
        "isis" => ("##", "a double sharp is written ##"),
        "eses" => ("bb", "a double flat is written bb"),
        "n" | "♮" => ("", "a natural is the letter alone"),
        // German Es and As are flats, and English-built programs write s for
        // a sharp.
        "s" if matches!(letter, 'A' | 'E') => {
            return Some(format!(
                "\"{name}\" is not a note; a sharp is written # and a flat b: {letter}#{octave} or \
                 {letter}b{octave}"
            ));
        }
        "s" => ("#", "a sharp is written #"),
        // LilyPond in English and in its own names, and the plus of others.
        "qs" | "ih" | "+" => ("q#", "a quarter sharp is written q#"),
        "qf" | "eh" => ("qb", "a quarter flat is written qb"),
        "tqs" | "isih" => ("tq#", "three quarters sharp is written tq#"),
        "tqf" | "eseh" => ("tqb", "three quarters flat is written tqb"),
        _ => return None,
    };
    Some(format!(
        "\"{name}\" is not a note; {rule}: {letter}{sign}{octave}"
    ))
}

/// What to say of `left`, which stands against a note or a rest that was read,
/// `head` where it is one pitched note.
fn left_over(left: &str, head: Option<&Head>, valued: bool, marked: bool) -> Option<String> {
    let mut chars = left.chars();
    let first = chars.next()?;
    let alone = chars.next().is_none_or(|next| !next.is_alphanumeric());
    let natural = head.filter(|head| head.drum.is_none() && head.pitch.alter_quarters == 0);
    // Before the arms for `#` and `b`, which an arrowed sign starts with too.
    let quarter = QUARTER_SIGNS.iter().find(|(written, _)| {
        left.strip_prefix(written)
            .is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    });
    if let (Some(head), Some((written, _))) = (natural, quarter) {
        return Some(format!(
            "a quarter tone's sign goes before the octave: {}{written}{}",
            head.pitch.step.as_str(),
            head.pitch.octave
        ));
    }
    Some(match first {
        '?' | '=' => "? and = go right after the octave: F#4=/4".to_string(),
        '.' if marked => "a dot follows the value, before the marks: C4/4.!p".to_string(),
        '.' => "a dot follows the value: C4/4.".to_string(),
        '#' | '♯' | 'b' | '♭' if alone => {
            let head = natural?;
            let (name, sign) = match first {
                '#' | '♯' => ("sharp", "#"),
                _ => ("flat", "b"),
            };
            format!(
                "a {name} goes before the octave: {}{sign}{}",
                head.pitch.step.as_str(),
                head.pitch.octave
            )
        }
        ',' => "no commas: a space alone separates notes".to_string(),
        '\\' => format!(
            "there are no backslashes; a mark starts with !, so this is {}",
            left.replace('\\', "!")
        ),
        ':' => "a value follows a slash, not a colon: C4/4".to_string(),
        ']' => "] closes no chord: a chord opens with [, as [C4 E4]/2".to_string(),
        _ if first.is_alphabetic() && !valued => {
            "a value is a number after a slash: C4/4 is a quarter, C4/8 an eighth".to_string()
        }
        _ => return None,
    })
}

/// A staff line's staff, and the voice it names.
#[derive(Clone)]
struct LineStaff {
    staff: StaffRef,
    voice: u8,
}

struct Reader {
    lines: Vec<Line>,
    faults: Vec<Fault>,
    line: usize,
    /// The bar whose lines are being read.
    bar: Option<BarRef>,
    /// The staff of the line being read.
    staff: Option<LineStaff>,
    /// Where the next token of a voice line starts, in whole notes.
    onset: Option<Beats>,
    /// The value carried along a voice line.
    value: Option<Length>,
    /// The bar line the lines being read stand under, and where it is among
    /// them.
    naming: Option<(BarRef, usize)>,
    /// What has been read of each bar since the last line that changes more
    /// than the music of one.
    named: HashMap<BarRef, Named>,
    twice: Option<Twice>,
}

struct Named {
    /// Of its first bar line.
    line: usize,
    /// The music lines, by what stands before their colons, and where each is
    /// among the lines.
    heads: Vec<(String, usize)>,
}

/// Lines held back from the first that its bar already has, until the next bar
/// line tells whose they are.
struct Twice {
    bar: BarRef,
    /// The bar's line among the lines, where it is not the first of the bar.
    again: Option<usize>,
    /// The line that is repeated, among the lines.
    was: usize,
    lines: Vec<Line>,
}

/// What stands before the colon of a music line.
fn head_text(statement: &Statement) -> String {
    let line = statement.to_string();
    line.split(':').next().unwrap_or_default().to_string()
}

/// The name and dots of a value, as `4.`.
fn value_of(text: &str) -> Option<(NoteValue, u8)> {
    let name = text.trim_end_matches('.');
    let dots = text.len() - name.len();
    let value = NoteValue::ALL
        .into_iter()
        .find(|&value| value_name(value) == Some(name))?;
    (dots <= 4).then_some((value, dots as u8))
}

/// `5` or `#15`.
fn bar_of(text: &str) -> Option<BarRef> {
    match text.strip_prefix('#') {
        Some(position) => position
            .parse()
            .ok()
            .filter(|&position| position > 0)
            .map(BarRef::Position),
        None => text.parse().ok().map(BarRef::Number),
    }
}

fn bars_of(text: &str) -> Option<Bars> {
    Some(match text.split_once('-') {
        Some((first, last)) => Bars {
            first: bar_of(first)?,
            last: Some(bar_of(last)?),
        },
        None => Bars {
            first: bar_of(text)?,
            last: None,
        },
    })
}

/// `P1` or `P1.2`.
fn staff_of(text: &str) -> Option<StaffRef> {
    let (part, staff) = match text.split_once('.') {
        Some((part, staff)) => (part, Some(staff.parse().ok().filter(|&staff| staff > 0)?)),
        None => (text, None),
    };
    is_id(part).then(|| StaffRef {
        part: part.to_string(),
        staff,
    })
}

/// What follows `copy`: the bars, a staff, `to`, a bar and a staff.
fn copy_of(words: &[&str]) -> Option<Verb> {
    let at = words.iter().position(|&word| word == "to")?;
    let (bars, from) = match words[..at] {
        [bars] => (bars, None),
        [bars, from] => (bars, Some(staff_of(from)?)),
        _ => return None,
    };
    let (to, onto) = match words[at + 1..] {
        [to] => (to, None),
        // A staff to put them on needs the staff they come from.
        [to, onto] if from.is_some() => (to, Some(staff_of(onto)?)),
        _ => return None,
    };
    Some(Verb::Copy {
        bars: bars_of(bars)?,
        from,
        to: bar_of(to)?,
        onto,
    })
}

/// `3`, `3.5` or `2+1/3`.
fn beat_of(text: &str) -> Option<Beats> {
    let digits = |text: &str| {
        (!text.is_empty() && text.len() <= 6 && text.bytes().all(|next| next.is_ascii_digit()))
            .then(|| text.parse::<i64>().ok())
            .flatten()
    };
    if let Some((whole, fraction)) = text.split_once('+') {
        let (over, under) = fraction.split_once('/')?;
        let under = digits(under).filter(|&under| under > 0)?;
        return Some(Beats::from_integer(digits(whole)?) + Beats::new(digits(over)?, under));
    }
    match text.split_once('.') {
        Some((whole, fraction)) => {
            let under = 10_i64.pow(u32::try_from(fraction.len()).ok()?.min(6));
            Some(Beats::from_integer(digits(whole)?) + Beats::new(digits(fraction)?, under))
        }
        None => digits(text).map(Beats::from_integer),
    }
}

/// The sharps of a key given as `G`, `Cm`, `3b` or `1#`.
fn key_of(text: &str) -> Option<i8> {
    const MAJOR: [&str; 15] = [
        "Cb", "Gb", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E", "B", "F#", "C#",
    ];
    const MINOR: [&str; 15] = [
        "Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "C#m", "G#m", "D#m",
        "A#m",
    ];
    if let Some(named) = [MAJOR, MINOR]
        .iter()
        .find_map(|names| names.iter().position(|name| *name == text))
    {
        return Some(named as i8 - 7);
    }
    let (count, sign) = match text.strip_suffix('#') {
        Some(count) => (count, 1),
        None => (text.strip_suffix('b')?, -1),
    };
    let count: i8 = count.parse().ok().filter(|count| (0..=7).contains(count))?;
    Some(sign * count)
}

fn metre_of(text: &str) -> Option<TimeSignature> {
    match text {
        "free" => return Some(TimeSignature::Free),
        "common" => return Some(TimeSignature::new(4, 4).with_symbol(TimeSymbol::Common)),
        "cut" => return Some(TimeSignature::new(2, 2).with_symbol(TimeSymbol::Cut)),
        _ => {}
    }
    let (groups, beat_type) = text.split_once('/')?;
    let beat_type: u8 = beat_type
        .parse()
        .ok()
        .filter(|unit: &u8| unit.is_power_of_two())?;
    let groups: Vec<u8> = groups
        .split('+')
        .map(|group| group.parse().ok().filter(|&group| group > 0))
        .collect::<Option<_>>()?;
    let beats: u32 = groups.iter().map(|&group| u32::from(group)).sum();
    (beats <= 64).then(|| TimeSignature::grouped(groups, beat_type))
}

fn clef_of(text: &str) -> Option<Clef> {
    CLEFS
        .iter()
        .find(|(name, _)| *name == text)
        .map(|&(_, clef)| clef)
}

fn interval_of(text: &str) -> Option<Interval> {
    let down = text.starts_with('-');
    let rest = text.strip_prefix(['-', '+'])?;
    let quality = rest.chars().next()?;
    let number: u32 = rest[quality.len_utf8()..].parse().ok()?;
    let perfect = matches!(number.checked_sub(1)? % 7, 0 | 3 | 4);
    let fits = match quality {
        'P' => perfect,
        'M' | 'm' => !perfect,
        'A' | 'd' => true,
        _ => false,
    };
    (fits && number <= 29).then_some(Interval {
        down,
        quality,
        number,
    })
}

/// What follows `transpose`: the bars or `all`, staves, an interval and
/// `with-key`.
fn transposition_of(words: &[&str]) -> Option<Verb> {
    let (words, with_key) = match words {
        [rest @ .., "with-key"] => (rest, true),
        _ => (words, false),
    };
    let [bars, staves @ .., interval] = words else {
        return None;
    };
    Some(Verb::Transpose(Transposition {
        bars: match *bars {
            "all" => None,
            bars => Some(bars_of(bars)?),
        },
        staves: staves
            .iter()
            .map(|staff| staff_of(staff))
            .collect::<Option<_>>()?,
        interval: interval_of(interval)?,
        with_key,
    }))
}

fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|next| next.is_alphanumeric() || matches!(next, '_' | '-'))
}

/// `P1`, `P1.2`, `P1v2` or `P1.2v2`.
fn head_of(text: &str) -> Option<LineStaff> {
    let digits = |text: &str| {
        text.bytes()
            .all(|next| next.is_ascii_digit())
            .then(|| text.parse::<u8>().ok())
            .flatten()
            .filter(|&number| number > 0)
    };
    let (part, staff, voice) = match text.split_once('.') {
        Some((part, rest)) => match rest.split_once('v') {
            Some((staff, voice)) => (part, Some(digits(staff)?), digits(voice)?),
            None => (part, Some(digits(rest)?), 1),
        },
        None => match text
            .rsplit_once('v')
            .and_then(|(part, voice)| Some((part, digits(voice)?)))
        {
            Some((part, voice)) if !part.is_empty() => (part, None, voice),
            _ => (text, None, 1),
        },
    };
    is_id(part).then(|| LineStaff {
        staff: StaffRef {
            part: part.to_string(),
            staff: staff.map(usize::from),
        },
        voice,
    })
}

impl Reader {
    fn push(&mut self, statement: Statement) {
        match &statement {
            Statement::Bar { bar, .. } => {
                let bar = *bar;
                self.settle(Some(bar));
                self.naming = Some((bar, self.lines.len()));
                self.named.entry(bar).or_insert(Named {
                    line: self.line,
                    heads: Vec::new(),
                });
            }
            Statement::Voice { .. }
            | Statement::Lyrics { .. }
            | Statement::Chords { .. }
            | Statement::Instrument { .. } => {
                let line = Line {
                    number: self.line,
                    statement,
                };
                if let Some(twice) = &mut self.twice {
                    twice.lines.push(line);
                    return;
                }
                if let Some((bar, at)) = self.naming
                    && let Some(named) = self.named.get_mut(&bar)
                {
                    let head = head_text(&line.statement);
                    match named.heads.iter().find(|held| held.0 == head) {
                        Some(&(_, was)) => {
                            let again = self.lines[at].number != named.line;
                            self.twice = Some(Twice {
                                bar,
                                again: again.then_some(at),
                                was,
                                lines: vec![line],
                            });
                            return;
                        }
                        None => named.heads.push((head, self.lines.len())),
                    }
                }
                self.lines.push(line);
                return;
            }
            Statement::Comment(_) => {}
            _ => self.forget_bars(),
        }
        self.lines.push(Line {
            number: self.line,
            statement,
        });
    }

    /// After a verb or a change of the score a bar may rightly be written anew.
    fn forget_bars(&mut self) {
        self.settle(None);
        self.naming = None;
        self.named.clear();
    }

    /// Says what the lines held back are, `next` being the bar line that
    /// follows them. A number passed over, or other notes with nothing after
    /// them, mean a bar line that is missing or misnumbered: they are then read
    /// as the bar after, so that nothing else follows from it. A line that only
    /// comes twice is left to what builds the bars.
    fn settle(&mut self, next: Option<BarRef>) {
        let Some(twice) = self.twice.take() else {
            return;
        };
        let Some(first) = twice.lines.first() else {
            return;
        };
        let differs = twice.lines.iter().any(|line| {
            let head = head_text(&line.statement);
            self.named[&twice.bar]
                .heads
                .iter()
                .any(|(held, at)| *held == head && self.lines[*at].statement != line.statement)
        });
        let after = twice.bar.later(1);
        let shifted = match next {
            Some(next) => next == twice.bar.later(2),
            None => differs,
        };
        let mut lines = Vec::new();
        match twice.again {
            Some(at) if shifted || differs => {
                let line = self.lines[at].number;
                let message = format!(
                    "bar {} has its bar line on line {} already, with other notes under it: \
                     should this be bar {after}?",
                    twice.bar, self.named[&twice.bar].line
                );
                self.say("bar-order", message, line, twice.bar, None);
                if shifted {
                    if let Statement::Bar { bar, .. } = &mut self.lines[at].statement {
                        *bar = after;
                    }
                    lines = twice.lines;
                }
            }
            // Words come after their notes, which would have come twice before
            // them where a bar line were missing.
            None if shifted && !matches!(first.statement, Statement::Lyrics { .. }) => {
                let head = head_text(&first.statement);
                let (staff, instead) = match &first.statement {
                    Statement::Voice { staff, voice, .. } => {
                        let mut instead =
                            format!("A second voice is {staff}v{}", voice.saturating_add(1));
                        if staff.staff == Some(1) {
                            instead.push_str(&format!(
                                ", the lower staff of a piano {}.2",
                                staff.part
                            ));
                        }
                        (Some((staff.clone(), *voice)), instead)
                    }
                    Statement::Instrument { .. } => {
                        (None, "A bar has one instrument line for a part".to_string())
                    }
                    _ => (None, "A bar's chord names go on one line".to_string()),
                };
                let message = format!(
                    "bar {} already has a {head} line (line {}): is the line `bar {after}` missing \
                     above this one? {instead}",
                    twice.bar, self.lines[twice.was].number
                );
                let at = first.number;
                self.say("voice-repeated", message, at, twice.bar, staff);
                self.lines.push(Line {
                    number: at,
                    statement: Statement::Bar {
                        bar: after,
                        short: false,
                        items: Vec::new(),
                    },
                });
                lines = twice.lines;
            }
            _ => lines = twice.lines,
        }
        self.lines.extend(lines);
    }

    /// A fault of a line that is not the one being read.
    fn say(
        &mut self,
        code: &'static str,
        message: String,
        line: usize,
        bar: BarRef,
        on: Option<(StaffRef, u8)>,
    ) {
        let mut finding = Finding::error(code, message);
        finding.line = Some(line);
        match bar {
            BarRef::Number(number) => finding.bar = Some(number),
            BarRef::Position(position) => {
                finding.position = Some(position);
                finding.by_position = true;
            }
        }
        if let Some((staff, voice)) = on {
            finding.part = Some(staff.part);
            finding.staff = staff.staff;
            finding.voice = Some(voice);
        }
        self.faults.push(Fault {
            finding,
            onset: None,
            metre: false,
        });
    }

    fn fault(&mut self, code: &'static str, message: impl Into<String>) {
        let mut finding = Finding::error(code, message);
        finding.line = Some(self.line);
        match self.bar {
            Some(BarRef::Number(number)) => finding.bar = Some(number),
            Some(BarRef::Position(position)) => {
                finding.position = Some(position);
                finding.by_position = true;
            }
            None => {}
        }
        if let Some(head) = &self.staff {
            finding.part = Some(head.staff.part.clone());
            finding.staff = head.staff.staff;
            finding.voice = Some(head.voice);
        }
        self.faults.push(Fault {
            finding,
            onset: self.onset,
            metre: false,
        });
    }

    fn statement(&mut self, content: &str) {
        let mut cursor = Cursor::new(content);
        let first = cursor.word();
        if first.starts_with("```") {
            self.fault(
                "unknown-line",
                "this is a Markdown fence; send the lines inside it alone",
            );
            return;
        }

        for comment in ["#", "//"] {
            if content.starts_with(comment) {
                self.comment_sign(content);
                return;
            }
        }
        if let Some((bar, line)) = bar_spelt_otherwise(content) {
            self.bar = None;
            self.fault("bar-order", format!("a bar line is written: bar {bar}"));
            self.bar_line(Cursor::new(&line));
            return;
        }

        let word = first.split([':', '=']).next().unwrap_or(first);
        let header = HEADERS.into_iter().find(|field| field.name() == word);
        let keyword =
            header.is_some() || VERBS.contains(&word) || matches!(word, "part" | "group" | "bar");
        let rest = cursor.rest.trim_start();
        // A staff line has a colon before any quote; a part may be called by a
        // keyword, and then only the colon tells.
        let colon = content
            .find(':')
            .filter(|&at| content.find('"').is_none_or(|quote| at < quote));
        if let Some(at) = colon
            && (!keyword || first.contains(':'))
        {
            let head: Vec<&str> = content[..at].split_whitespace().collect();
            if header.is_some() && head.len() < 2 {
                self.fault(
                    "unknown-line",
                    format!("{word} takes no colon: {word} \"...\""),
                );
                return;
            }
            self.staff_line(&head, &content[at + 1..]);
            return;
        }

        if let Some(field) = header {
            self.header(field, rest);
        } else if VERBS.contains(&word) {
            self.verb(first, rest);
        } else {
            match word {
                "part" => self.part(cursor),
                "group" => self.group(cursor),
                "bar" => self.bar_line(cursor),
                _ => match NOT_VERBS.iter().find(|(name, _)| *name == word) {
                    // As of a verb that cannot be read, the numbers of the
                    // bars after it are not known.
                    Some((name, instead)) => {
                        self.bar = None;
                        self.forget_bars();
                        self.fault(
                            "bad-verb",
                            format!(
                                "there is no {name}: {instead}; the verbs are insert, delete, \
                                 copy, rebar and transpose"
                            ),
                        );
                    }
                    None => self.fault(
                        "unknown-line",
                        "not a line of the form; a line of notes starts with its staff and a \
                         colon (P1: C4/4 D4), and a bar with `bar 1`",
                    ),
                },
            }
        }
    }

    /// Says that `written` opens a comment as other languages do.
    fn comment_sign(&mut self, written: &str) {
        let said = written.trim_start_matches(['#', '/']).trim();
        self.fault("unknown-line", format!("a comment starts with %: % {said}"));
    }

    fn verb(&mut self, word: &str, rest: &str) {
        // The lines that follow are not those of the bar before.
        self.bar = None;
        self.forget_bars();
        let words: Vec<&str> = rest.split_whitespace().collect();
        let (verb, usage) = match word {
            "insert" => (
                match words[..] {
                    [count, side @ ("before" | "after"), bar] => count
                        .parse()
                        .ok()
                        .filter(|count| (1..=INSERT_AT_MOST).contains(count))
                        .zip(bar_of(bar))
                        .map(|(count, bar)| Verb::Insert {
                            count,
                            after: side == "after",
                            bar,
                        }),
                    _ => None,
                },
                "insert 4 after 8, or insert 2 before 1; 1000 bars at most",
            ),
            "delete" => (
                match words[..] {
                    [bars] => bars_of(bars).map(Verb::Delete),
                    _ => None,
                },
                "delete 9, or delete 9-10; a part is taken out by part P1 none",
            ),
            "copy" => (
                copy_of(&words),
                "copy 1-4 to 9, copy 1-4 P1.1 to 9, or copy 1-8 P1.1 to 1 P2",
            ),
            "rebar" => (
                match words[..] {
                    [bars, metre] => bars_of(bars).zip(metre.split_once('/')).and_then(
                        |(bars, (beats, unit))| {
                            let beats = beats.parse().ok().filter(|beats| (1..=64).contains(beats));
                            let unit = unit.parse().ok().filter(|unit: &u8| unit.is_power_of_two());
                            beats
                                .zip(unit)
                                .map(|(beats, unit)| Verb::Rebar { bars, beats, unit })
                        },
                    ),
                    _ => None,
                },
                "rebar 5-8 3/4",
            ),
            "transpose" => (
                transposition_of(&words),
                "transpose all -M2 with-key, or transpose 5-8 P1 +M3; an interval is + or -, then \
                 P, M, m, A or d, and a number: +P8 is an octave up",
            ),
            // A verb with something stuck to it, such as `delete:`.
            _ => (None, "a verb and what it takes, with spaces: delete 9-10"),
        };
        match verb {
            Some(verb) => self.push(Statement::Verb(verb)),
            None => {
                let said = (word == "transpose")
                    .then(|| transposition_fault(&words))
                    .flatten();
                self.fault("bad-verb", said.unwrap_or_else(|| format!("write {usage}")));
            }
        }
    }

    fn header(&mut self, field: Field, rest: &str) {
        let mut cursor = Cursor::new(rest);
        if let Some(text) = cursor.curly() {
            let written = format!("{} ", field.name());
            self.fault("bad-item", straight_quotes(&written, &text));
            return;
        }
        let value = match cursor.string() {
            Some(value) => Some(Some(value)),
            None => cursor.eat("none").then_some(None),
        };
        match value.filter(|_| cursor.rest.trim().is_empty()) {
            Some(value) => self.push(Statement::Header { field, value }),
            None => {
                let name = field.name();
                self.fault(
                    "bad-item",
                    format!("write the text of {name} in quotes: {name} \"...\""),
                );
            }
        }
    }

    fn part(&mut self, mut cursor: Cursor) {
        let mut id = cursor.word();
        if let Some(bare) = id.strip_suffix(':').filter(|bare| is_id(bare)) {
            id = bare;
            self.fault("bad-item", format!("a part line takes no colon: part {id}"));
        }
        if !is_id(id) {
            self.fault(
                "bad-item",
                "a part is written as part P1 \"Flute\" clefs=treble; its id is letters, digits, _ and -",
            );
            return;
        }
        let id = id.to_string();
        cursor.spaces();
        if cursor.rest == "none" {
            self.push(Statement::Part { id, part: None });
            return;
        }
        let mut part = PartSpec {
            name: cursor.string(),
            items: Vec::new(),
        };
        if let Some(text) = cursor.curly() {
            let written = format!("part {id} ");
            self.fault("bad-item", straight_quotes(&written, &text));
        }
        // Read as a name it would rename the part. `show` never writes a name
        // without the clefs after it.
        if part.name.as_deref() == Some("none") && cursor.rest.trim().is_empty() {
            part.name = None;
            self.fault(
                "bad-item",
                format!("to take a part out, write part {id} none, without quotes"),
            );
        }
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                break;
            }
            let key = cursor.until(|next| next == '=' || next.is_whitespace());
            let spaced = cursor.equals();
            let given = spaced.is_some();
            if given && let Some(text) = cursor.curly() {
                let written = format!("{key}=");
                self.fault("bad-item", straight_quotes(&written, &text));
                continue;
            }
            let string = cursor.rest.starts_with('"');
            let value = match given {
                true => match cursor.string() {
                    Some(text) => Some(text),
                    None => Some(cursor.until(char::is_whitespace).to_string()),
                },
                false => None,
            };
            if spaced == Some(true) {
                let value = value.as_deref().unwrap_or_default();
                let written = match string {
                    true => quoted(value),
                    false => value.to_string(),
                };
                self.fault("bad-item", format!("no spaces around =: {key}={written}"));
            }
            // As with a name, the words that belong to it are one fault.
            if key == "instrument" && given && !string {
                let mut name = value.clone().unwrap_or_default();
                let mut more = false;
                loop {
                    let before = cursor.rest;
                    let word = cursor.word();
                    if word.is_empty() || word.contains('=') {
                        cursor.rest = before;
                        break;
                    }
                    name = format!("{name} {word}");
                    more = true;
                }
                if more {
                    let message = format!(
                        "write the instrument in quotes: instrument={}",
                        quoted(&name)
                    );
                    self.fault("bad-item", message);
                    continue;
                }
            }
            if let ("instrument", Some(value)) = (key, value.as_deref()) {
                match instrument_named(value) {
                    Ok(instrument) => part.items.push(PartItem::Instrument(instrument)),
                    Err(near) => self.fault("bad-item", no_instrument(value, near)),
                }
                continue;
            }
            let item = match (key, value.as_deref()) {
                ("clefs", Some(value)) => value
                    .split(',')
                    .map(clef_of)
                    .collect::<Option<Vec<_>>>()
                    .map(PartItem::Clefs),
                ("short", Some(value)) => Some(PartItem::Short(value.to_string())),
                ("sounds", Some(value)) => interval_of(value).map(PartItem::Sounds),
                ("before", Some(value)) => Some(PartItem::Before(value.to_string())),
                _ => None,
            };
            match item {
                Some(item) => part.items.push(item),
                None => {
                    let message = match key {
                        "clefs" => "clefs= takes one clef a staff, with commas and no spaces: \
                                    treble, bass, alto, tenor, percussion, treble-8, treble+8, \
                                    bass-8, bass+8"
                            .to_string(),
                        "sounds" => "sounds= is the interval from written to sounding: -M2 for \
                                     a B flat clarinet or trumpet, -P5 for a horn in F, -P8 for \
                                     a double bass"
                            .to_string(),
                        "clef" => format!(
                            "a part line takes clefs=, with an s: clefs={}",
                            value.unwrap_or_default()
                        ),
                        _ if !given
                            && clef_of(key).is_some()
                            && let Some(PartItem::Clefs(clefs)) = part.items.last() =>
                        {
                            let held = clefs.iter().filter_map(|&clef| clef_name(clef));
                            format!(
                                "clefs= takes one clef a staff, with commas and no spaces: \
                                 clefs={},{key}",
                                held.collect::<Vec<_>>().join(",")
                            )
                        }
                        // A name without its quotes, whose words are one fault.
                        _ if !given
                            && part.name.is_none()
                            && part.items.is_empty()
                            && key.starts_with(char::is_uppercase) =>
                        {
                            let mut name = key.to_string();
                            loop {
                                let before = cursor.rest;
                                let word = cursor.word();
                                if word.is_empty() || word.contains('=') {
                                    cursor.rest = before;
                                    break;
                                }
                                name = format!("{name} {word}");
                            }
                            let said =
                                format!("write the name in quotes: part {id} {}", quoted(&name));
                            part.name = Some(name);
                            said
                        }
                        _ => format!(
                            "a part line takes a name in quotes, clefs=, short=, sounds=, \
                             instrument= and before=, or none alone, which takes the part out; \
                             not \"{key}\""
                        ),
                    };
                    self.fault("bad-item", message);
                }
            }
        }
        self.push(Statement::Part {
            id,
            part: Some(part),
        });
    }

    fn group(&mut self, mut cursor: Cursor) {
        let symbol = match cursor.word() {
            "bracket" => Some(GroupSymbol::Bracket),
            "brace" => Some(GroupSymbol::Brace),
            "line" => Some(GroupSymbol::Line),
            _ => None,
        };
        // Which dash of the range parts the two ids takes the ids to say.
        let range = cursor.word().split_once('-');
        cursor.spaces();
        let name = cursor.string();
        if let Some(text) = cursor.curly() {
            self.fault("bad-item", straight_quotes("group ... ", &text));
            return;
        }
        match (symbol, range) {
            (Some(symbol), Some((first, last))) if cursor.rest.trim().is_empty() => {
                self.push(Statement::Group {
                    symbol,
                    first: first.to_string(),
                    last: last.to_string(),
                    name,
                });
            }
            _ => self.fault(
                "bad-item",
                "a group is written as group bracket P1-P4, or brace or line, with no spaces in the range",
            ),
        }
    }

    fn bar_line(&mut self, mut cursor: Cursor) {
        let number = cursor.word();
        let colon = number.strip_suffix(':').and_then(bar_of);
        if let Some(bar) = colon {
            self.bar = None;
            self.fault("bar-order", format!("a bar line takes no colon: bar {bar}"));
        }
        let Some(bar) = bar_of(number).or(colon) else {
            self.bar = None;
            self.forget_bars();
            self.fault("bar-order", "a bar line starts with its number: bar 1");
            return;
        };
        self.bar = Some(bar);
        let (mut short, mut items) = (false, Vec::new());
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                break;
            }
            if cursor.rest.starts_with('#') || cursor.rest.starts_with("//") {
                self.comment_sign(cursor.rest);
                break;
            }
            let word = cursor.until(|next| next == '=' || next.is_whitespace());
            let Some(spaced) = cursor.equals() else {
                match word {
                    "short" => short = true,
                    "major" | "minor" => self.fault(
                        "bad-item",
                        "key= takes one word: key=G is G major, key=Em is E minor",
                    ),
                    _ => self.fault(
                        "bad-item",
                        format!("\"{word}\" is nothing a bar line takes; items are written as key=G time=3/4"),
                    ),
                }
                continue;
            };
            if let Some(text) = cursor.curly() {
                let written = format!("{word}=");
                self.fault("bad-item", straight_quotes(&written, &text));
                continue;
            }
            let string = cursor.string();
            let value = match &string {
                Some(text) => text.clone(),
                None => cursor.until(char::is_whitespace).to_string(),
            };
            if spaced {
                let written = match string.is_some() {
                    true => quoted(&value),
                    false => value.clone(),
                };
                self.fault("bad-item", format!("no spaces around =: {word}={written}"));
            }
            let (word, beat) = match word.split_once('@') {
                Some((word, beat)) => (word, Some(beat)),
                None => (word, None),
            };
            match self.item(word, beat, &value, string.is_some()) {
                Some(item) => items.push(item),
                None => {
                    if word == "time"
                        && let Some(fault) = self.faults.last_mut()
                    {
                        fault.metre = true;
                    }
                }
            }
        }
        self.push(Statement::Bar { bar, short, items });
    }

    /// One `word@beat=value` of a bar line, or `None` with the fault said.
    fn item(&mut self, word: &str, beat: Option<&str>, value: &str, string: bool) -> Option<Item> {
        let none = !string && value == "none";
        let text = || (!none).then(|| value.to_string());
        let (parsed, remedy): (Option<ItemValue>, &str) = match word {
            "key" => (
                key_of(value).map(ItemValue::Key),
                "key= is a name, as G for G major or Em for E minor, or a count, as 2# or 3b",
            ),
            "time" => (
                metre_of(value).map(ItemValue::Time),
                "time= is as 3/4, 3+2/8, common, cut or free",
            ),
            // A number alone would be printed as the words of the tempo.
            "tempo" if !string && !value.chars().any(char::is_alphabetic) => {
                let mut digits = value.split(|c: char| !c.is_ascii_digit());
                let rate = digits.rfind(|run| !run.is_empty()).unwrap_or("96");
                self.fault(
                    "bad-item",
                    format!(
                        "tempo= is words, as tempo=\"Allegro\"; {rate} a minute is \
                         metronome=4:{rate}"
                    ),
                );
                return None;
            }
            "tempo" => (Some(ItemValue::Tempo(text())), ""),
            "tempo-change" => (Some(ItemValue::TempoChange(text())), ""),
            "rehearsal" => (Some(ItemValue::Rehearsal(text())), ""),
            "metronome" => {
                let mark = value.split_once(':').and_then(|(beat, rate)| {
                    let (beat, dots) = value_of(beat)?;
                    (!rate.is_empty()).then(|| Metronome {
                        beat,
                        dots,
                        per_minute: rate.to_string(),
                    })
                });
                (
                    match none {
                        true => Some(ItemValue::Metronome(None)),
                        false => mark.map(|mark| ItemValue::Metronome(Some(mark))),
                    },
                    "metronome= is a value and a rate, as 4:96 or 4.:60",
                )
            }
            "repeat" => (
                match value {
                    "start" => Some(Some(Repeat::Start)),
                    "end" => Some(Some(Repeat::End)),
                    "both" => Some(Some(Repeat::Both)),
                    "none" => Some(None),
                    _ => None,
                }
                .map(ItemValue::Repeat),
                "repeat= is start, end or both",
            ),
            "times" => (
                match none {
                    true => Some(None),
                    false => value.parse().ok().filter(|&times| times > 1).map(Some),
                }
                .map(ItemValue::Times),
                "times= is how often a repeated section is played, as 3",
            ),
            "ending" => (
                match none {
                    true => Some(None),
                    false => value
                        .split(',')
                        .map(|number| number.parse::<u8>().ok().filter(|&number| number > 0))
                        .collect::<Option<Vec<_>>>()
                        .map(Some),
                }
                .map(ItemValue::Ending),
                "ending= is as 1, 2 or 1,2, with no spaces",
            ),
            "line" => (
                match value {
                    "double" => Some(Some(Barline::Double)),
                    "final" => Some(Some(Barline::Final)),
                    "regular" => Some(Some(Barline::Regular)),
                    "none" => Some(None),
                    _ => None,
                }
                .map(ItemValue::Barline),
                "line= is double, final or regular",
            ),
            "break" => (
                match value {
                    "system" => Some(Some(Break::System)),
                    "page" => Some(Some(Break::Page)),
                    "none" => Some(None),
                    _ => None,
                }
                .map(ItemValue::Break),
                "break= is system, page or none",
            ),
            "sign" => (
                match Sign::ALL.into_iter().find(|sign| sign.name() == value) {
                    Some(sign) => Some(Some(sign)),
                    None => none.then_some(None),
                }
                .map(ItemValue::Sign),
                "sign= is segno, coda, to-coda, fine, dc-fine, dc-coda, ds-fine or ds-coda",
            ),
            _ => {
                self.fault(
                    "bad-item",
                    format!(
                        "there is no bar item {word}; they are key, time, tempo, metronome, \
                         tempo-change, rehearsal, repeat, times, ending, line, break and sign"
                    ),
                );
                return None;
            }
        };
        let Some(value) = parsed else {
            self.fault("bad-item", format!("{remedy}, not \"{value}\""));
            return None;
        };
        let in_words = matches!(value, ItemValue::Sign(Some(sign)) if sign.words().is_some());
        let placed = matches!(
            value,
            ItemValue::Tempo(_)
                | ItemValue::Metronome(_)
                | ItemValue::TempoChange(_)
                | ItemValue::Rehearsal(_)
                | ItemValue::Sign(_)
        );
        let beat = match beat {
            None => Beats::from_integer(i64::from(!in_words)),
            Some(beat) => match beat_of(beat).filter(|&at| at >= Beats::from_integer(1)) {
                Some(at) if placed || at == Beats::from_integer(1) => at,
                Some(_) => {
                    self.fault(
                        "bad-item",
                        format!("{word} is the whole bar's and takes no @beat"),
                    );
                    return None;
                }
                None => {
                    self.fault(
                        "beat-range",
                        format!("\"{beat}\" is no beat; beats count from 1, as @3 or @2.5"),
                    );
                    return None;
                }
            },
        };
        Some(Item { beat, value })
    }

    fn staff_line(&mut self, head: &[&str], body: &str) {
        if let [staff, "lyrics", verse] = head
            && verse.parse::<u8>().is_ok()
        {
            self.fault(
                "unknown-line",
                format!("a verse number stands against lyrics: {staff} lyrics{verse}:"),
            );
            return;
        }
        // Alone it reads as the notes of a part of that name; where they are no
        // notes, it is a line of words or chord names without its staff.
        if let [word] = *head
            && (word == "chords"
                || word == "instrument"
                || word
                    .strip_prefix("lyrics")
                    .is_some_and(|verse| verse.is_empty() || verse.parse::<u8>().is_ok()))
        {
            let said = self.faults.len();
            self.value = None;
            self.sequence(&mut Cursor::new(body), false, Beats::from_integer(1));
            if self.faults.len() > said {
                self.faults.truncate(said);
                let (what, staff) = match word {
                    "chords" => ("chord names", "staff, as P1 chords"),
                    "instrument" => ("an instrument", "part, as P1 instrument"),
                    _ => ("words", "staff, as P1 lyrics"),
                };
                self.fault(
                    "unknown-line",
                    format!("a line of {what} starts with its {staff}: {}", body.trim()),
                );
                return;
            }
        }
        if let [part, "instrument"] = *head {
            self.instrument_line(part, body.trim());
            return;
        }
        let parsed = head.first().copied().and_then(head_of);
        let Some(parsed) = parsed.filter(|_| head.len() <= 2) else {
            self.fault(
                "unknown-line",
                "not a staff; write P1: notes, P1.2v2: notes, P1 lyrics: words or P1 chords: C@1",
            );
            return;
        };
        self.staff = Some(parsed.clone());
        let body = body.trim();
        let kind = head.get(1).copied();
        let verse =
            kind.and_then(|kind| kind.strip_prefix("lyrics"))
                .and_then(|verse| match verse {
                    "" => Some(1),
                    _ => verse.parse::<u8>().ok().filter(|&verse| verse > 0),
                });
        if kind.is_some() && kind != Some("chords") && verse.is_none() {
            let message = match kind.filter(|kind| kind.starts_with('v')) {
                Some(voice) => format!(
                    "a voice is written against its staff, with no space: {}{voice}:",
                    head[0]
                ),
                None => "after the staff comes a colon, lyrics, lyrics2, chords or instrument"
                    .to_string(),
            };
            self.fault("unknown-line", message);
            return;
        }
        if body.is_empty() {
            self.fault(
                "unknown-line",
                "nothing follows the colon; write - to take a line out",
            );
            return;
        }
        let empty = body == "-";
        let LineStaff { staff, voice } = parsed;
        match (kind, verse) {
            (None, _) => {
                self.onset = Some(Beats::from_integer(0));
                self.value = None;
                let events = match empty {
                    true => Vec::new(),
                    false => self.sequence(&mut Cursor::new(body), false, Beats::from_integer(1)),
                };
                self.onset = None;
                self.push(Statement::Voice {
                    staff,
                    voice,
                    events,
                });
            }
            (_, Some(verse)) => {
                let syllables = match empty {
                    true => Vec::new(),
                    false => self.syllables(body),
                };
                self.push(Statement::Lyrics {
                    staff,
                    voice,
                    verse,
                    syllables,
                });
            }
            _ => {
                let chords = match empty {
                    true => Vec::new(),
                    false => self.chords(body),
                };
                self.push(Statement::Chords { staff, chords });
            }
        }
    }

    /// What follows `P1 instrument:`.
    fn instrument_line(&mut self, part: &str, body: &str) {
        if let Some(staff) = staff_of(part).filter(|staff| staff.staff.is_some()) {
            let message = format!(
                "an instrument is the whole part's: write {} instrument:",
                staff.part
            );
            self.fault("unknown-line", message);
            return;
        }
        if !is_id(part) {
            let message = "not a part; write P1 instrument: \"Oboe\"";
            self.fault("unknown-line", message);
            return;
        }
        let part = part.to_string();
        if body == "-" {
            self.push(Statement::Instrument { part, switch: None });
            return;
        }

        let said = self.faults.len();
        let mut cursor = Cursor::new(body);
        let mut switch = SwitchSpec::default();
        if let Some(name) = cursor.string() {
            self.switch_instrument(&name, &mut switch);
        } else if let Some(name) = cursor.curly() {
            let written = format!("{part} instrument: ");
            self.fault("bad-item", straight_quotes(&written, &name));
        }
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                break;
            }
            let before = cursor.rest;
            let key = cursor.until(|next| next == '=' || next.is_whitespace());
            let Some(spaced) = cursor.equals() else {
                // Where nothing is read yet, a name that lacks its quotes.
                let message = match switch == SwitchSpec::default() && self.faults.len() == said {
                    true => {
                        let end = before.find("sounds=").or_else(|| before.find("short="));
                        let (name, rest) = before.split_at(end.unwrap_or(before.len()));
                        cursor.rest = rest;
                        format!(
                            "write the instrument in quotes: {part} instrument: {}",
                            quoted(name.trim())
                        )
                    }
                    false => format!(
                        "an instrument line takes a name in quotes, sounds= and short=; \
                         not \"{key}\""
                    ),
                };
                self.fault("bad-item", message);
                continue;
            };
            if let Some(text) = cursor.curly() {
                let written = format!("{key}=");
                self.fault("bad-item", straight_quotes(&written, &text));
                continue;
            }
            let string = cursor.rest.starts_with('"');
            let value = match cursor.string() {
                Some(text) => text,
                None => cursor.until(char::is_whitespace).to_string(),
            };
            if spaced {
                let written = match string {
                    true => quoted(&value),
                    false => value.clone(),
                };
                self.fault("bad-item", format!("no spaces around =: {key}={written}"));
            }
            match key {
                "sounds" => match interval_of(&value) {
                    Some(interval) => switch.sounds = Some(interval),
                    None => self.fault(
                        "bad-item",
                        "sounds= is the interval from written to sounding: -M2, +P8, or +P1 for \
                         concert pitch",
                    ),
                },
                "short" if string => switch.short = Some(Some(value)),
                "short" if value == "own" => switch.short = Some(None),
                "short" => self.fault(
                    "bad-item",
                    "write the short name in quotes, short=\"Picc.\": short=\"\" prints none, \
                     and short=own the part's own",
                ),
                _ => self.fault(
                    "bad-item",
                    format!(
                        "an instrument line takes a name in quotes, sounds= and short=; not \
                         \"{key}\""
                    ),
                ),
            }
        }
        if self.faults.len() > said {
            return;
        }
        if switch.instrument.is_none() && switch.sounds.is_none() {
            let message = format!(
                "name the instrument, {part} instrument: \"Oboe\", say its sounds=, or write - to \
                 take a change off"
            );
            self.fault("bad-item", message);
            return;
        }
        self.push(Statement::Instrument {
            part,
            switch: Some(switch),
        });
    }

    /// The instrument a line names between its quotes.
    fn switch_instrument(&mut self, name: &str, switch: &mut SwitchSpec) {
        let plain = Instrument::all()
            .iter()
            .filter(|row| row.family == Family::Staves)
            .any(|row| folded(&instrument_name(row.instrument)) == folded(name));
        if plain {
            let message = format!(
                "{} is a choice of a staff, not an instrument to change to: name an instrument, \
                 and write clef= for another clef",
                quoted(name)
            );
            self.fault("bad-item", message);
            return;
        }
        match instrument_named(name) {
            Ok(instrument) => switch.instrument = Some(instrument),
            Err(near) => self.fault("bad-item", no_instrument(name, near)),
        }
    }

    fn syllables(&mut self, body: &str) -> Vec<Syllable> {
        let mut cursor = Cursor::new(body);
        let mut syllables = Vec::new();
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                return syllables;
            }
            if let Some(text) = cursor.string() {
                let after = cursor.until(char::is_whitespace);
                if !matches!(after, "" | "-") {
                    self.fault(
                        "unknown-token",
                        format!(
                            "\"{after}\" stands against a quoted syllable; put a space between"
                        ),
                    );
                }
                syllables.push(Syllable::Text {
                    text,
                    hyphen: after == "-",
                });
                continue;
            }
            let word = cursor.until(char::is_whitespace);
            let syllable = match word {
                "_" => Syllable::Held,
                "*" => Syllable::Nothing,
                "-" | "|" => {
                    let message = match word {
                        "-" => "the hyphen goes right after its syllable: Twin- kle",
                        _ => "there is no |; each bar has its own lyrics line",
                    };
                    self.fault("unknown-token", message);
                    continue;
                }
                word if word.starts_with('-') => {
                    self.fault(
                        "unknown-token",
                        format!(
                            "\"{word}\": the hyphen goes after the syllable before, as Twin- kle"
                        ),
                    );
                    Syllable::Nothing
                }
                word => {
                    let (text, hyphen) = match word.strip_suffix('-') {
                        Some(text) => (text, true),
                        None => (word, false),
                    };
                    Syllable::Text {
                        text: text.replace('~', " "),
                        hyphen,
                    }
                }
            };
            syllables.push(syllable);
        }
    }

    fn chords(&mut self, body: &str) -> Vec<ChordName> {
        let mut cursor = Cursor::new(body);
        let mut chords = Vec::new();
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                return chords;
            }
            let name = cursor.string().unwrap_or_else(|| {
                cursor
                    .until(|next| next == '@' || next.is_whitespace())
                    .to_string()
            });
            let beat = match cursor.eat("@") {
                true => beat_of(cursor.until(char::is_whitespace))
                    .filter(|&beat| beat >= Beats::from_integer(1)),
                false => {
                    cursor.until(char::is_whitespace);
                    None
                }
            };
            match beat {
                Some(beat) => chords.push(ChordName { name, beat }),
                None => self.fault(
                    "chord-name",
                    format!("a chord name takes its beat, counted from 1: {name}@1"),
                ),
            }
        }
    }

    /// The tokens of a voice line, or of what stands within braces where each
    /// event lasts `factor` of its written value.
    fn sequence(&mut self, cursor: &mut Cursor, braced: bool, factor: Beats) -> Vec<Token> {
        let said = self.faults.len();
        let mut tokens = Vec::new();
        let mut graces: Vec<GraceGroup> = Vec::new();
        loop {
            cursor.spaces();
            if cursor.rest.is_empty() {
                if braced {
                    self.fault("unknown-token", "a { is never closed with }");
                }
                break;
            }
            if cursor.eat("}") {
                if braced {
                    break;
                }
                self.fault("unknown-token", "a } closes nothing");
                continue;
            }
            let slash = cursor.rest.starts_with("slash{");
            if cursor.eat("grace{") || cursor.eat("slash{") {
                if let Some(notes) = self.graces(cursor) {
                    graces.push(GraceGroup { slash, notes });
                }
                continue;
            }
            if cursor.eat("clef=") {
                let name = cursor.until(|next| next.is_whitespace() || next == '}');
                match clef_of(name) {
                    Some(clef) => tokens.push(Token::Clef(clef)),
                    None => self.fault(
                        "unknown-token",
                        format!("\"{name}\" is no clef; treble, bass, alto, tenor, percussion"),
                    ),
                }
                continue;
            }
            if let Some(tuplet) = self.tuplet(cursor, braced, factor) {
                tokens.extend(tuplet);
                if cursor.rest.starts_with('/') {
                    self.fault(
                        "unknown-token",
                        "the values stand on the notes within the braces, with none after them: \
                         3{C4/8 D4 E4}",
                    );
                    Self::skip(cursor);
                }
                continue;
            }
            let Some(mut event) = self.event(cursor) else {
                self.value = None;
                continue;
            };
            event.graces = std::mem::take(&mut graces);
            match event.length.or(self.value) {
                Some(Length::Value { value, dots }) => {
                    self.value = Some(Length::Value { value, dots });
                    let length = otofu_model::Duration::dotted(value, dots)
                        .whole_notes(&TimeSignature::Free);
                    self.onset = self.onset.map(|onset| onset + length * factor);
                }
                Some(Length::Exact(length)) => {
                    self.value = None;
                    self.onset = self.onset.map(|onset| onset + length * factor);
                }
                Some(Length::Bar) | None => {
                    self.value = None;
                    self.onset = None;
                }
            }
            tokens.push(Token::Event(event));
        }
        // The note they lead to may be the one that could not be read.
        if !graces.is_empty() && self.faults.len() == said {
            self.fault(
                "unknown-token",
                "grace notes stand before the note they lead to",
            );
        }
        tokens
    }

    /// The tuplet that starts here, if one does.
    fn tuplet(
        &mut self,
        cursor: &mut Cursor,
        braced: bool,
        factor: Beats,
    ) -> Option<Option<Token>> {
        let brace = cursor.rest.find('{')?;
        let written = &cursor.rest[..brace];
        let (actual, normal) = match written.split_once(':') {
            Some((actual, normal)) => (actual, Some(normal)),
            None => (written, None),
        };
        let digits =
            |text: &str| !text.is_empty() && text.bytes().all(|next| next.is_ascii_digit());
        if !digits(actual) || !normal.is_none_or(digits) {
            return None;
        }
        cursor.rest = &cursor.rest[brace + 1..];
        // Not gone into, so that no depth of braces can exhaust the stack.
        if braced {
            self.fault("tuplet-count", "tuplets do not nest");
            cursor.until(|next| next == '}');
            cursor.eat("}");
            return Some(None);
        }
        let count = |text: &str| text.parse::<u16>().ok().filter(|n| (1..1000).contains(n));
        let ratio = count(actual).and_then(|actual| match normal {
            Some(normal) => count(normal).map(|normal| TupletRatio::new(actual, normal)),
            None => usual_ratio(actual),
        });
        if ratio.is_none() {
            self.fault(
                "tuplet-count",
                format!("\"{written}{{\" says no tuplet; write 3{{ for a triplet, or both numbers, as 9:8{{"),
            );
        }
        let ratio = ratio.unwrap_or(TupletRatio::new(3, 2));
        let factor = factor * Beats::new(ratio.normal.into(), ratio.actual.into());
        let events = self.sequence(cursor, true, factor);
        Some(Some(Token::Tuplet { ratio, events }))
    }

    /// The notes within one pair of grace braces; `None` where they are not
    /// closed, which is then all there is to say.
    fn graces(&mut self, cursor: &mut Cursor) -> Option<Vec<Event>> {
        let mut notes = Vec::new();
        loop {
            cursor.spaces();
            if cursor.eat("}") {
                break;
            }
            if cursor.rest.is_empty() {
                self.fault("unknown-token", "a { is never closed with }");
                return None;
            }
            match self.event(cursor) {
                Some(event) if matches!(event.body, Body::Notes(_)) => notes.push(event),
                Some(_) => self.fault("unknown-token", "only notes stand within grace braces"),
                None => {}
            }
        }
        if notes.is_empty() {
            self.fault("unknown-token", "grace braces hold at least one note");
        }
        Some(notes)
    }

    /// Leaves what is left of a token that could not be read.
    fn skip(cursor: &mut Cursor) {
        cursor.until(|next| next.is_whitespace() || next == '}');
    }

    /// A note, a chord or a rest with its value and marks. `None` with the
    /// fault said where there is none; the cursor is then past the token.
    fn event(&mut self, cursor: &mut Cursor) -> Option<Event> {
        let mut ahead = cursor.rest.chars();
        let first = ahead.next()?;
        let second = ahead.next();
        let rest =
            matches!(first, 'r' | 's' | 'x') && second.is_none_or(|next| !next.is_alphanumeric());
        let body = if rest {
            cursor.rest = &cursor.rest[1..];
            match first {
                'r' => Body::Rest,
                's' => Body::Space,
                _ => Body::Unwritable,
            }
        } else if first == '[' {
            Body::Notes(self.chord(cursor)?)
        } else if let Some(mut head) = drum_of(cursor) {
            head.sign = self.drum_sign(cursor)?;
            Body::Notes(vec![head])
        } else if matches!(first.to_ascii_uppercase(), 'A'..='G') {
            let Some(mut head) = self.pitch(cursor) else {
                Self::skip(cursor);
                return None;
            };
            head.sign = sign_of(cursor);
            Body::Notes(vec![head])
        } else {
            let token = cursor.until(|next| next.is_whitespace() || next == '}');
            // At least one character, so that the reader moves on.
            if token.is_empty() {
                cursor.rest = &cursor.rest[first.len_utf8()..];
            }
            self.fault("unknown-token", no_token(token));
            return None;
        };

        let mut length = None;
        if cursor.eat("/") {
            let written = cursor.until(|next| !(next.is_ascii_alphanumeric() || next == '.'));
            length = match written {
                "bar" => Some(Length::Bar),
                _ if rest && cursor.rest.starts_with('/') => {
                    cursor.eat("/");
                    let under = cursor.until(|next| !next.is_ascii_digit());
                    match (written.parse::<i64>(), under.parse::<i64>()) {
                        (Ok(over), Ok(under))
                            if (1..=4096).contains(&over) && (1..=4096).contains(&under) =>
                        {
                            Some(Length::Exact(Beats::new(over, under)))
                        }
                        _ => None,
                    }
                }
                _ => value_of(written).map(|(value, dots)| Length::Value { value, dots }),
            };
            let fits = match length {
                None => false,
                Some(Length::Bar | Length::Exact(_)) => rest,
                Some(Length::Value { .. }) => true,
            };
            if !fits {
                self.fault(
                    "unknown-token",
                    match written {
                        "bar" => "only a rest fills a bar (r/bar); give a note its value".to_string(),
                        _ => format!(
                            "\"{written}\" is no value; values are 1 2 4 8 16 32 64 128 256, breve and long, \
                             with . for a dot, and triplets are 3{{ }}"
                        ),
                    },
                );
                Self::skip(cursor);
                return None;
            }
        }

        let marks = self.marks(cursor)?;
        if !cursor.at_end_of_token() {
            let left = cursor.until(|next| next.is_whitespace() || next == '}');
            let head = match &body {
                Body::Notes(heads) if heads.len() == 1 => heads.first(),
                _ => None,
            };
            let message = left_over(left, head, length.is_some(), !marks.is_empty())
                .unwrap_or_else(|| {
                    format!("\"{left}\" is left over after a note; separate notes with spaces")
                });
            self.fault("unknown-token", message);
            return None;
        }
        Some(Event {
            graces: Vec::new(),
            body,
            length,
            marks,
        })
    }

    /// The notes of the chord that starts here. One bracket is one mistake:
    /// the first thing wrong in it is all that is said.
    fn chord(&mut self, cursor: &mut Cursor) -> Option<Vec<Head>> {
        const UNCLOSED: &str = "a [ is never closed with ]: [C4 E4]/2";
        cursor.eat("[");
        if !cursor.rest.contains(']') {
            self.fault("unknown-token", UNCLOSED);
            cursor.until(|next| next == '}');
            return None;
        }
        let token_end = |next: char| next.is_whitespace() || next == ']' || next == '}';
        let mut heads = Vec::new();
        loop {
            cursor.spaces();
            if cursor.eat("]") {
                if !heads.is_empty() {
                    return Some(heads);
                }
                self.fault("unknown-token", "[ ] holds at least one note");
                Self::skip(cursor);
                return None;
            }
            if cursor.rest.is_empty() || cursor.rest.starts_with(['}', '[']) {
                self.fault("unknown-token", UNCLOSED);
                break;
            }
            let head = match drum_of(cursor) {
                Some(head) => Some(head),
                None if matches!(cursor.peek(), Some('a'..='g' | 'A'..='G')) => self.pitch(cursor),
                None => {
                    let token = cursor.until(token_end);
                    self.fault("unknown-token", no_token(token));
                    None
                }
            };
            let Some(mut head) = head else {
                break;
            };
            head.tie = cursor.eat("~");
            head.sign = match head.drum {
                Some(_) => match self.drum_sign(cursor) {
                    Some(sign) => sign,
                    None => break,
                },
                None => sign_of(cursor),
            };
            if !cursor.peek().is_none_or(token_end) {
                let left = cursor.until(token_end);
                let message = match left.starts_with('/') {
                    true => "the value goes after the bracket: [C4 E4]/2".to_string(),
                    false => left_over(left, Some(&head), true, false).unwrap_or_else(|| {
                        format!("\"{left}\" does not go within a chord; marks follow the ]")
                    }),
                };
                self.fault("unknown-token", message);
                break;
            }
            heads.push(head);
        }
        cursor.until(|next| next == ']');
        cursor.eat("]");
        Self::skip(cursor);
        None
    }

    fn pitch(&mut self, cursor: &mut Cursor) -> Option<Head> {
        let token = cursor.rest;
        let step = match cursor.peek()?.to_ascii_uppercase() {
            'C' => Step::C,
            'D' => Step::D,
            'E' => Step::E,
            'F' => Step::F,
            'G' => Step::G,
            'A' => Step::A,
            _ => Step::B,
        };
        cursor.rest = &cursor.rest[1..];
        // Before `#` and `b`, which the arrowed signs start with.
        let sign_named = QUARTER_SIGNS
            .iter()
            .find(|(written, _)| cursor.eat(written))
            .map(|&(_, sign)| sign);
        let quarters = match sign_named {
            Some(sign) => sign.quarters(),
            None if cursor.eat("##") => 4,
            None if cursor.eat("#") => 2,
            None if cursor.eat("bb") => -4,
            None if cursor.eat("b") => -2,
            None => 0,
        };
        let digits = cursor.until(|next| !next.is_ascii_digit());
        let octave = digits.parse::<i8>().ok().filter(|_| digits.len() == 1);
        let Some(octave) = octave else {
            let whole = Cursor::new(token)
                .until(|next| next.is_whitespace() || matches!(next, '/' | ']' | '}' | '!'));
            let letter = step.as_str();
            let message = match cursor.peek() {
                Some('-') => format!("\"{whole}\" is not a note; a flat is written b: {letter}b4"),
                _ if digits.len() <= 1 && slip(whole).is_some() => slip(whole).unwrap_or_default(),
                _ if digits.len() > 1 => format!(
                    "there is no octave {digits}; a value goes after a slash: {letter}4/{}",
                    &digits[1..]
                ),
                _ if digits.is_empty() && whole.len() == 1 => {
                    format!("\"{whole}\" needs an octave: {letter}4; C4 is middle C")
                }
                // Only where the token ends here, so that `whole` is the note alone.
                _ if digits.is_empty()
                    && sign_named.is_some()
                    && cursor.peek().is_none_or(|next| {
                        next.is_whitespace() || matches!(next, '/' | ']' | '}' | '!')
                    }) =>
                {
                    format!("\"{whole}\" needs an octave: {whole}4")
                }
                // A word this long was meant as something else.
                _ if whole.len() > 2 => no_token(whole),
                _ => format!("\"{whole}\" is not a note; {NOTES_ARE}"),
            };
            self.fault("unknown-token", message);
            return None;
        };
        Some(Head {
            pitch: Pitch::altered(step, quarters, octave),
            drum: None,
            sign_named,
            sign: SignMark::Needed,
            tie: false,
        })
    }

    /// A drum takes no `?` or `=`, having no sharp or flat.
    fn drum_sign(&mut self, cursor: &mut Cursor) -> Option<SignMark> {
        if sign_of(cursor) == SignMark::Needed {
            return Some(SignMark::Needed);
        }
        self.fault(
            "unknown-token",
            "? and = are of sharps and flats; a drum has none",
        );
        Self::skip(cursor);
        None
    }

    /// The marks written right after a note or a rest.
    fn marks(&mut self, cursor: &mut Cursor) -> Option<Vec<Mark>> {
        let mut marks = Vec::new();
        loop {
            if cursor.eat("~") {
                marks.push(Mark::Tie);
            } else if cursor.eat(")") {
                marks.push(Mark::SlurEnd);
            } else if cursor.eat("(") {
                marks.push(Mark::SlurStart);
            } else if cursor.eat("!") {
                let name = cursor.until(|next| !(next.is_ascii_alphanumeric() || next == '-'));
                let (value, string) = if cursor.eat("=") {
                    let value = cursor.until(|next| {
                        next.is_whitespace() || matches!(next, '!' | '}' | '~' | '(' | ')')
                    });
                    (Some(value), None)
                } else {
                    if let Some(text) = cursor.curly() {
                        let written = format!("!{name}");
                        self.fault("bad-mark", straight_quotes(&written, &text));
                        return None;
                    }
                    (None, cursor.string())
                };
                match mark_of(name, value, string) {
                    Ok(mark) => marks.push(mark),
                    Err(message) => {
                        self.fault("bad-mark", message);
                        Self::skip(cursor);
                        return None;
                    }
                }
            } else {
                return Some(marks);
            }
        }
    }
}

fn sign_of(cursor: &mut Cursor) -> SignMark {
    if cursor.eat("?") {
        SignMark::Bracketed
    } else if cursor.eat("=") {
        SignMark::Printed
    } else {
        SignMark::Needed
    }
}

/// What to say of a token that is nothing, by what it looks like.
fn no_token(token: &str) -> String {
    if let Some(message) = slip(token) {
        return message;
    }
    let after_slash = token
        .strip_prefix('/')
        .is_some_and(|rest| rest.starts_with(|next: char| next.is_ascii_digit()));
    match token.chars().next() {
        Some('(') if token[1..].starts_with(|next: char| next.is_ascii_digit()) => {
            format!("\"{token}\": a triplet is written 3{{C4/8 D4 E4}}")
        }
        Some(']') => "] closes no chord: a chord opens with [, as [C4 E4]/2".to_string(),
        Some(',') => "no commas: a space alone separates notes".to_string(),
        Some('/') if after_slash => {
            format!("\"{token}\": a value is written against its note, with no space: C4/4")
        }
        Some('g' | 's') if matches!(token, "grace" | "slash") => {
            format!("{token} notes stand within braces: {token}{{D5/8}} C5/4")
        }
        Some('!') => {
            format!("\"{token}\": a mark follows its note with no space between: C4/4!f")
        }
        Some('(') => {
            "( goes after the first note of the slur, not before it: C4/4( D4)".to_string()
        }
        Some(')') => ") goes right after the last note of the slur, with no space".to_string(),
        Some('~') => "~ goes right after the note it holds: C4/2~".to_string(),
        Some('|') => "there is no |; each bar is under its own `bar` line".to_string(),
        Some('\\') => format!("\"{token}\": there are no backslashes; a mark starts with !, as !f"),
        Some('#') => {
            format!("\"{token}\": a comment starts with %, and a sharp follows its letter: F#4")
        }
        Some('/') => format!("\"{token}\": a comment starts with %"),
        // A word, rather than one letter and what follows it.
        _ if token
            .chars()
            .take_while(|next| next.is_alphabetic())
            .count()
            > 1 =>
        {
            format!(
                "\"{token}\" is not a note or a drum; {NOTES_ARE}; the drums are {}",
                drums::list()
            )
        }
        _ => format!("\"{token}\" is not a note; {NOTES_ARE}"),
    }
}

/// The head of the drum the next word names, which the cursor passes over. A
/// word with a number or a sharp after it is no drum's name.
fn drum_of(cursor: &mut Cursor) -> Option<Head> {
    let end = cursor
        .rest
        .find(|next: char| !(next.is_ascii_alphabetic() || next == '-'))
        .unwrap_or(cursor.rest.len());
    let (word, rest) = cursor.rest.split_at(end);
    if rest.starts_with(|next: char| next.is_ascii_digit() || next == '#') {
        return None;
    }
    let head = drums::head(drums::key(word)?);
    cursor.rest = rest;
    Some(head)
}

/// The mark called `name`, with what follows its `=` or in quotes.
fn mark_of(name: &str, value: Option<&str>, string: Option<String>) -> Result<Mark, String> {
    let words = matches!(name, "text" | "tech");
    if words {
        return match string {
            Some(text) if name == "text" => Ok(Mark::Text(text)),
            Some(text) => Ok(Mark::Tech(text)),
            None => Err(format!(
                "write the words in quotes right after it: !{name}\"dolce\""
            )),
        };
    }
    if string.is_some() {
        return Err(format!("!{name} takes no words"));
    }
    if value.is_none()
        && let Some(usual) = match name {
            "finger" => Some(1),
            "tremolo" => Some(3),
            "staff" => Some(2),
            _ => None,
        }
    {
        return Err(format!("!{name} takes a value: !{name}={usual}"));
    }
    match (name, value) {
        ("finger", Some(value)) => {
            return Ok(Mark::Finger(value.split(',').map(str::to_string).collect()));
        }
        ("staff", Some(value)) => {
            let staff = value.parse().ok().filter(|&staff| staff > 0);
            return staff
                .map(Mark::Staff)
                .ok_or_else(|| "!staff= is the number of a staff of the part".to_string());
        }
        ("tremolo", Some(value)) => {
            let strokes = value
                .parse()
                .ok()
                .filter(|strokes| (1..=5).contains(strokes));
            return strokes
                .map(Mark::Tremolo)
                .ok_or_else(|| "!tremolo= is 1 to 5 strokes".to_string());
        }
        _ => {}
    }

    let (name, end) = match name.strip_suffix("-end") {
        Some(name) => (name, true),
        None => (name, false),
    };
    let line = [
        LineKind::Cresc,
        LineKind::Dim,
        LineKind::Pedal,
        LineKind::Octave(1),
        LineKind::Octave(-1),
        LineKind::Octave(2),
        LineKind::Octave(-2),
    ]
    .into_iter()
    .find(|line| line.name() == Some(name));
    if let Some(line) = line {
        let after = value == Some("after") && !matches!(line, LineKind::Octave(_));
        if value.is_some() && !(end && after) {
            return Err(format!(
                "!{name} takes no =; a hairpin or a pedal may end with -end=after"
            ));
        }
        return Ok(match end {
            true => Mark::End { line, after },
            false => Mark::Start(line),
        });
    }

    const DYNAMICS: &str = "!ppp !pp !p !mp !mf !f !ff !fff !sfz !sf !fp !rfz !fz";
    let plain = !end && value.is_none();
    let mark = match name {
        "ped-change" => Some(Mark::PedalChange),
        "fermata" => Some(Mark::Fermata),
        "arpeggio" => Some(Mark::Arpeggio),
        _ if is_dynamic_name(name) => Some(Mark::Dynamic(name.to_string())),
        _ => ARTICULATIONS
            .iter()
            .find(|(known, _)| *known == name)
            .map(|&(_, articulation)| Mark::Articulation(articulation))
            .or_else(|| {
                ORNAMENTS
                    .iter()
                    .find(|(known, _)| *known == name)
                    .map(|&(_, ornament)| Mark::Ornament(ornament))
            }),
    };
    let known = mark.is_some();
    mark.filter(|_| plain).ok_or_else(|| {
        let dynamic = match name {
            "forte" => Some("f"),
            "piano" => Some("p"),
            "mezzoforte" | "mezzo-forte" => Some("mf"),
            "mezzopiano" | "mezzo-piano" => Some("mp"),
            "fortissimo" => Some("ff"),
            "pianissimo" => Some("pp"),
            "sforzando" | "sforzato" => Some("sfz"),
            _ => None,
        };
        if let Some(dynamic) = dynamic {
            return format!("a dynamic is written !{dynamic}; they are {DYNAMICS}");
        }
        let end = if end { "-end" } else { "" };
        match name {
            _ if known && !end.is_empty() => format!(
                "!{name} has no -end; only hairpins, pedals and octave lines do"
            ),
            _ if known => format!("!{name} takes no value"),
            "stacc" => "the mark is !staccato".to_string(),
            "spicc" => "the mark is !spiccato".to_string(),
            "softaccent" => "the mark is !soft-accent".to_string(),
            "harm" | "harmonics" | "flageolet" => "the mark is !harmonic".to_string(),
            "openstring" => "the mark is !open-string".to_string(),
            "thumb" => "the mark is !thumb-position".to_string(),
            "snap" | "snap-pizz" | "bartok" => "the mark is !snap-pizzicato".to_string(),
            "fingernail" | "nail" => "the mark is !fingernails".to_string(),
            "plus" => "the mark is !stopped".to_string(),
            "half-stopped" | "half-open" => "the mark is !half-muted".to_string(),
            "slur" => "a slur is ( after its first note and ) after its last: C4/4( D4)".to_string(),
            "tie" => "a tie is ~ right after its note: C4/2~".to_string(),
            "triplet" => "a triplet is written 3{C4/8 D4 E4}".to_string(),
            "crescendo" | "<" => "a crescendo is !cresc on its first note and !cresc-end on its last".to_string(),
            "decresc" | "diminuendo" | "decrescendo" => {
                "a diminuendo is !dim on its first note and !dim-end on its last".to_string()
            }
            _ => format!(
                "there is no mark !{name}{end}; marks are dynamics as !f, !staccato !accent !fermata \
                 !trill and others, !cresc ... !cresc-end, and words as !text\"...\" or !tech\"...\""
            ),
        }
    })
}
