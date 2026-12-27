//! The text form: what each of its lines holds, how that is written and how it
//! is read. `show` makes these types from a score and `new` reads them from a
//! script.

use std::fmt;

use otofu_model::score::is_dynamic_name;
use otofu_model::{
    Articulation, Barline, Beats, BreathShape, CaesuraShape, Clef, ClefShape, GroupSymbol,
    NoteValue, OrnamentKind, Pitch, Step, TimeSignature, TimeSymbol, Transpose, TupletRatio,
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
    Before(String),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarRef {
    Number(u32),
    Position(usize),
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
            Self::ToCoda => Some("To Coda"),
            Self::Fine => Some("Fine"),
            Self::DcFine => Some("D.C. al Fine"),
            Self::DcCoda => Some("D.C. al Coda"),
            Self::DsFine => Some("D.S. al Fine"),
            Self::DsCoda => Some("D.S. al Coda"),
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
pub const ARTICULATIONS: [(&str, Articulation); 9] = [
    ("staccato", Articulation::Staccato),
    ("staccatissimo", Articulation::Staccatissimo),
    ("accent", Articulation::Accent),
    ("marcato", Articulation::Marcato),
    ("tenuto", Articulation::Tenuto),
    ("up-bow", Articulation::UpBow),
    ("down-bow", Articulation::DownBow),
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

/// A pitch as the form writes it: `F#4`, `Bb3`. A quarter tone has no spelling
/// in it, and is only named so in a message.
pub fn pitch_name(pitch: Pitch) -> String {
    let sign = match pitch.alter_quarters {
        -4 => "bb",
        -2 => "b",
        0 => "",
        2 => "#",
        4 => "##",
        _ => " (a quarter tone)",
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
            None => out.write_str(&pitch_name(self.pitch))?,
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
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let (lines, unclosed) = logical_lines(&text);
    for (number, content, comment) in lines {
        reader.line = number;
        reader.staff = None;
        reader.onset = None;
        let content = content.trim();
        if Some(number) == unclosed {
            reader.fault(
                "string-open",
                "a quote opened on this line is never closed; a quote inside a string is written twice",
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

/// The lines of `text`, and the number of the one that opens a string nothing
/// closes.
fn logical_lines(text: &str) -> (Vec<Logical>, Option<usize>) {
    let mut lines = Vec::new();
    let (mut content, mut comment) = (String::new(), None);
    let (mut number, mut start) = (1, 1);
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
        self.lines.push(Line {
            number: self.line,
            statement,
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
                _ => self.fault(
                    "unknown-line",
                    "not a line of the form; a line of notes starts with its staff and a colon \
                     (P1: C4/4 D4), and a bar with `bar 1`",
                ),
            }
        }
    }

    fn verb(&mut self, word: &str, rest: &str) {
        // The lines that follow are not those of the bar before.
        self.bar = None;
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
                "delete 9, or delete 9-10",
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
            None => self.fault("bad-verb", format!("write {usage}")),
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
        let id = cursor.word();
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
            let given = cursor.eat("=");
            if given && let Some(text) = cursor.curly() {
                let written = format!("{key}=");
                self.fault("bad-item", straight_quotes(&written, &text));
                continue;
            }
            let value = match given {
                true => match cursor.string() {
                    Some(text) => Some(text),
                    None => Some(cursor.until(char::is_whitespace).to_string()),
                },
                false => None,
            };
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
                        _ => format!(
                            "a part line takes a name in quotes, clefs=, short= and sounds=, not \"{key}\""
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
        let Some(bar) = bar_of(cursor.word()) else {
            self.bar = None;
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
            let word = cursor.until(|next| next == '=' || next.is_whitespace());
            if !cursor.eat("=") {
                match word {
                    "short" => short = true,
                    _ => self.fault(
                        "bad-item",
                        format!("\"{word}\" is nothing a bar line takes; items are written as key=G time=3/4"),
                    ),
                }
                continue;
            }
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
                "key= is a name, as G or Cm, or a count, as 2# or 3b",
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
                         tempo-change, rehearsal, repeat, times, ending, line and sign"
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
                None => "after the staff comes a colon, lyrics, lyrics2 or chords".to_string(),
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
                let notes = self.graces(cursor);
                graces.push(GraceGroup { slash, notes });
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
        if !graces.is_empty() {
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

    /// The notes within one pair of grace braces.
    fn graces(&mut self, cursor: &mut Cursor) -> Vec<Event> {
        let mut notes = Vec::new();
        loop {
            cursor.spaces();
            if cursor.eat("}") {
                break;
            }
            if cursor.rest.is_empty() {
                self.fault("unknown-token", "a { is never closed with }");
                break;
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
        notes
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
            let mut head = self.pitch(cursor)?;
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
            let message = match left.chars().next() {
                Some('?' | '=') => "? and = go right after the octave: F#4=/4".to_string(),
                Some('.') => "a dot follows the value: C4/4.".to_string(),
                _ => format!("\"{left}\" is left over after a note; separate notes with spaces"),
            };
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

    fn chord(&mut self, cursor: &mut Cursor) -> Option<Vec<Head>> {
        cursor.eat("[");
        let mut heads = Vec::new();
        let mut failed = false;
        loop {
            cursor.spaces();
            if cursor.eat("]") {
                break;
            }
            if cursor.rest.is_empty() || cursor.rest.starts_with('}') {
                self.fault("unknown-token", "a [ is never closed with ]");
                return None;
            }
            let token_end = |next: char| next.is_whitespace() || next == ']' || next == '}';
            let mut head = match drum_of(cursor) {
                Some(head) => head,
                None if matches!(cursor.peek(), Some('a'..='g' | 'A'..='G')) => {
                    let Some(head) = self.pitch(cursor) else {
                        cursor.until(token_end);
                        failed = true;
                        continue;
                    };
                    head
                }
                None => {
                    let token = cursor.until(token_end);
                    self.fault("unknown-token", no_token(token));
                    failed = true;
                    continue;
                }
            };
            head.tie = cursor.eat("~");
            head.sign = match head.drum {
                Some(_) => match self.drum_sign(cursor) {
                    Some(sign) => sign,
                    None => {
                        failed = true;
                        continue;
                    }
                },
                None => sign_of(cursor),
            };
            if !cursor.peek().is_none_or(token_end) {
                let left = cursor.until(token_end);
                let message = match left.starts_with('/') {
                    true => "the value goes after the bracket: [C4 E4]/2".to_string(),
                    false => format!("\"{left}\" does not go within a chord; marks follow the ]"),
                };
                self.fault("unknown-token", message);
                failed = true;
            }
            heads.push(head);
        }
        if heads.is_empty() && !failed {
            self.fault("unknown-token", "[ ] holds at least one note");
        }
        if failed || heads.is_empty() {
            Self::skip(cursor);
            return None;
        }
        Some(heads)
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
        let alter = if cursor.eat("##") {
            2
        } else if cursor.eat("#") {
            1
        } else if cursor.eat("bb") {
            -2
        } else if cursor.eat("b") {
            -1
        } else {
            0
        };
        let digits = cursor.until(|next| !next.is_ascii_digit());
        let octave = digits.parse::<i8>().ok().filter(|_| digits.len() == 1);
        let Some(octave) = octave else {
            let whole = Cursor::new(token)
                .until(|next| next.is_whitespace() || matches!(next, '/' | ']' | '}' | '!'));
            let letter = step.as_str();
            let message = match cursor.peek() {
                Some('-') => format!("\"{whole}\" is not a note; a flat is written b: {letter}b4"),
                _ if digits.len() > 1 => format!(
                    "there is no octave {digits}; a value goes after a slash: {letter}4/{}",
                    &digits[1..]
                ),
                _ if digits.is_empty() && whole.len() == 1 => {
                    format!("\"{whole}\" needs an octave: {letter}4; C4 is middle C")
                }
                // A word this long was meant as something else.
                _ if whole.len() > 2 => no_token(whole),
                _ => format!("\"{whole}\" is not a note; {NOTES_ARE}"),
            };
            self.fault("unknown-token", message);
            Self::skip(cursor);
            return None;
        };
        Some(Head {
            pitch: Pitch::new(step, alter, octave),
            drum: None,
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
    match token.chars().next() {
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
        Some('/' | '#') => {
            format!("\"{token}\": a comment starts with %, a value follows its note")
        }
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
    mark.filter(|_| plain).ok_or_else(|| {
        let end = if end { "-end" } else { "" };
        match name {
            "stacc" => "the mark is !staccato".to_string(),
            "crescendo" | "<" => "a crescendo is !cresc on its first note and !cresc-end on its last".to_string(),
            "decresc" | "diminuendo" | "decrescendo" => {
                "a diminuendo is !dim on its first note and !dim-end on its last".to_string()
            }
            _ => format!(
                "there is no mark !{name}{end}; words are !text\"...\" (italic) or !tech\"...\" (upright)"
            ),
        }
    })
}
