//! The text form: what each of its lines holds and how that is written. `show`
//! makes these types from a score, and printing them gives the text.

use std::fmt;

use otofu_model::{
    Articulation, Barline, Beats, BreathShape, CaesuraShape, Clef, ClefShape, GroupSymbol,
    NoteValue, OrnamentKind, Pitch, TimeSignature, TimeSymbol, Transpose, TupletRatio,
};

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
    /// A line of its own that says nothing to a reader of the script.
    Comment(String),
}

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
    /// Counted from 1 in the lower number of the metre.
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
    pub pitch: Pitch,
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
            Self::Comment(text) => write!(out, "% {text}"),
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
        if self.beat != Beats::from_integer(1) {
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
        out.write_str(&pitch_name(self.pitch))?;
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
