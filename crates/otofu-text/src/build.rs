//! A score made from a script in the text form.
//!
//! A voice line is first laid out on its own ([`lay`]), which gives its events
//! and what reaches from them to other events. Curves, lines and syllables are
//! joined up once every bar is in place.

use std::collections::{BTreeMap, HashMap, HashSet};

use otofu_model::score::host_rank;
use otofu_model::{
    Accidental, Arpeggio, Barline, Beats, Break, Chord, Clef, ClefShape, Direction, DirectionAlign,
    DirectionKind, Duration, Enclosure, EndingStop, Event, Fermata, FermataShape, Fingering, Grace,
    GroupSymbol, Hairpin, Harmony, Id, Instrument, InstrumentSwitch, Key, Lyric, LyricAlign,
    Measure, MeasureAttributes, NameLanguage, Note, Ornament, Part, PartGroup, Pitch, Placement,
    QuarterForm, Rest, Score, ScoreInfo, Spanner, SpannerKind, Staff, Syllabic, TimeSignature,
    Transpose, Tremolo, TupletRatio, Voice,
};
use otofu_session::parts::{NewPart, played, playing, rules, state_at};

use crate::drums::{self, Tone};
use crate::finding::Finding;
use crate::form::{
    self, BarRef, Body, ChordName, Field, Interval, Item, ItemValue, Length, LineKind, Mark,
    PartItem, Repeat, Script, SignMark, StaffRef, Statement, SwitchSpec, Syllable, Token,
    signed_name,
};
use crate::place;

/// Whether `written`, the values of a tuplet's notes added up, makes the parts
/// its number says: all one value, plain or dotted, however the notes divide
/// them.
pub(crate) fn equal_parts(written: Beats, ratio: TupletRatio) -> bool {
    let part = written / i64::from(ratio.actual.max(1));
    matches!(*part.numer(), 1 | 3) && (*part.denom() as u64).is_power_of_two()
}

/// Reads `text` and builds the score it describes. The errors are those of
/// reading and of building together, by line.
pub fn from_text(text: &str) -> Result<Score, Vec<Finding>> {
    let read = form::read(text);
    let broken = read
        .faults
        .iter()
        .filter_map(|fault| fault.finding.line)
        .collect();
    let metre_lost = read
        .faults
        .iter()
        .filter(|fault| fault.metre)
        .filter_map(|fault| fault.finding.line)
        .min();
    let built = assemble(&read.script, &broken, metre_lost);
    if read.faults.is_empty() {
        return built;
    }
    let mut findings = form::finish(read.faults, &read.script);
    findings.extend(built.err().into_iter().flatten());
    findings.sort_by_key(|finding| finding.line);
    Err(findings)
}

/// The score `script` describes: its header and its bars.
pub fn build(script: &Script) -> Result<Score, Vec<Finding>> {
    assemble(script, &HashSet::new(), None)
}

/// What a voice line needs to know of its staff.
#[derive(Clone, Copy)]
pub(crate) struct Staffing {
    /// Counted from 0.
    pub staff: usize,
    pub staves: usize,
    /// Whether anything is sung on it, which puts words above rather than
    /// below.
    pub sung: bool,
}

/// What reaches from a chord to other chords, and what is printed before its
/// notes, note by note from the lowest.
#[derive(Default)]
pub(crate) struct Around {
    pub tied: Vec<bool>,
    /// With the sign a quarter tone is named by.
    pub signs: Vec<(SignMark, Option<Accidental>)>,
    pub slur_ends: usize,
    pub slur_starts: usize,
}

/// One event of a voice line.
pub(crate) struct Laid {
    pub event: Event,
    pub around: Around,
    pub graces: Vec<Around>,
    /// The starts and ends of hairpins, pedals and octave lines, as written.
    pub lines: Vec<Mark>,
}

#[derive(Default)]
pub(crate) struct LaidVoice {
    pub events: Vec<Laid>,
    /// The clef the line opens with.
    pub clef: Option<Clef>,
    /// A clef after the last event.
    pub closing_clef: Option<Clef>,
    pub length: Beats,
    /// Whether something could not be laid out, so that the length says
    /// nothing.
    pub broken: bool,
}

/// Why a `clef=` of a further voice is refused.
pub(crate) const CLEF_ON_FIRST: &str =
    "a clef is the whole staff's: put clef= on the first voice, whose notes it moves";

/// The clefs a laid line writes, each with the moment it stands at.
fn clefs(voice: &LaidVoice, time: &TimeSignature) -> Vec<(Beats, Clef)> {
    let mut onset = Beats::default();
    let mut clefs: Vec<(Beats, Clef)> = voice.clef.map(|clef| (onset, clef)).into_iter().collect();
    for laid in &voice.events {
        clefs.extend(laid.event.clef_change().map(|clef| (onset, clef)));
        onset += laid.event.whole_notes(time);
    }
    clefs.extend(voice.closing_clef.map(|clef| (onset, clef)));
    clefs
}

/// The events of one voice line in a bar of `time`. A finding has its code,
/// message and beat; the caller says where the line is.
pub(crate) fn lay(
    tokens: &[Token],
    time: &TimeSignature,
    on: Staffing,
    findings: &mut Vec<Finding>,
) -> LaidVoice {
    let mut laying = Laying {
        time,
        on,
        findings,
        value: None,
        clef: None,
        voice: LaidVoice::default(),
    };
    laying.tokens(tokens, None);
    laying.voice.closing_clef = laying.clef;
    laying.voice
}

struct Laying<'a> {
    time: &'a TimeSignature,
    on: Staffing,
    findings: &'a mut Vec<Finding>,
    /// The value carried along the line.
    value: Option<Length>,
    /// A clef that waits for the next event.
    clef: Option<Clef>,
    voice: LaidVoice,
}

pub(crate) fn direction(kind: DirectionKind) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset: Beats::default(),
        shift: 0,
        align: None,
    }
}

fn words(text: &str, italic: bool, bold: bool) -> DirectionKind {
    DirectionKind::Words {
        text: text.to_string(),
        italic,
        bold,
        size: None,
    }
}

impl Laying<'_> {
    fn error(&mut self, code: &'static str, message: impl Into<String>) {
        let mut finding = Finding::error(code, message);
        finding.beat = Some(place::beat(self.voice.length, self.time));
        self.findings.push(finding);
    }

    fn tokens(&mut self, tokens: &[Token], ratio: Option<TupletRatio>) {
        for token in tokens {
            match token {
                Token::Clef(clef) => match self.voice.events.is_empty() {
                    true => self.voice.clef = Some(*clef),
                    false => self.clef = Some(*clef),
                },
                Token::Tuplet {
                    ratio: inner,
                    events,
                } => self.tuplet(*inner, events),
                Token::Event(event) => self.event(event, ratio),
            }
        }
    }

    fn tuplet(&mut self, ratio: TupletRatio, tokens: &[Token]) {
        let first = self.voice.events.len();
        let before = self.voice.length;
        self.tokens(tokens, Some(ratio));
        let written =
            (self.voice.length - before) * i64::from(ratio.actual) / i64::from(ratio.normal.max(1));
        let whole = equal_parts(written, ratio);
        let end = self.voice.events.len();
        if !whole && !self.voice.broken {
            self.error(
                "tuplet-count",
                format!(
                    "the notes in {0}{{ }} do not make {0} equal parts: a triplet holds three \
                     eighths, or a quarter and an eighth",
                    ratio.actual
                ),
            );
            // Said of the tuplet, so at the beat it starts on.
            if let Some(finding) = self.findings.last_mut() {
                finding.beat = Some(place::beat(before, self.time));
            }
            self.voice.broken = true;
        }
        if first == end {
            return;
        }
        for (at, starts) in [(first, true), (end - 1, false)] {
            let (start, stop) = match &mut self.voice.events[at].event {
                Event::Chord(chord) => (&mut chord.tuplet_start, &mut chord.tuplet_stop),
                Event::Rest(rest) => (&mut rest.tuplet_start, &mut rest.tuplet_stop),
            };
            *if starts { start } else { stop } = true;
        }
    }

    fn event(&mut self, token: &form::Event, ratio: Option<TupletRatio>) {
        let length = match token.length.or(self.value) {
            Some(length) => length,
            None => {
                self.error(
                    "no-value",
                    "no value: the first note of a line says one, as C4/4, and so does the one \
                     after r/bar",
                );
                self.voice.broken = true;
                Length::Value {
                    value: otofu_model::NoteValue::Quarter,
                    dots: 0,
                }
            }
        };
        self.value = matches!(length, Length::Value { .. }).then_some(length);
        let duration = match length {
            Length::Value { value, dots } => Duration::dotted(value, dots),
            Length::Bar => Duration::Measure,
            Length::Exact(length) => Duration::Exact(length),
        };
        let duration = ratio.map_or(duration, |ratio| duration.with_tuplet(ratio));

        let mut lines = Vec::new();
        let (mut event, around, graces) = match &token.body {
            Body::Notes(heads) => {
                let (notes, mut around) = chord_of(heads);
                let mut chord = Chord {
                    notes,
                    ..Chord::single(Pitch::new(otofu_model::Step::C, 0, 4), duration)
                };
                let graces = self.graces(&token.graces, &mut chord);
                for mark in &token.marks {
                    self.chord_mark(mark, &mut chord, &mut around, &mut lines);
                }
                (Event::Chord(chord), around, graces)
            }
            body => {
                if *body == Body::Unwritable {
                    self.error(
                        "unwritable",
                        "x stands for what show cannot write, which a new score has nothing of; \
                         write notes or rests",
                    );
                }
                if !token.graces.is_empty() {
                    self.error("bad-mark", "grace notes lead to a note, not to a rest");
                }
                let mut rest = Rest::new(duration);
                rest.visible = *body != Body::Space;
                for mark in &token.marks {
                    self.rest_mark(mark, &mut rest, &mut lines);
                }
                (Event::Rest(rest), Around::default(), Vec::new())
            }
        };
        if let Some(clef) = self.clef.take() {
            *event.clef_change_mut() = Some(clef);
        }
        self.voice.length += event.whole_notes(self.time);
        self.voice.events.push(Laid {
            event,
            around,
            graces,
            lines,
        });
    }

    fn graces(&mut self, groups: &[form::GraceGroup], chord: &mut Chord) -> Vec<Around> {
        let mut arounds = Vec::new();
        for group in groups {
            let mut carried = None;
            for token in &group.notes {
                let Body::Notes(heads) = &token.body else {
                    continue;
                };
                carried = token.length.or(carried);
                let value = match carried {
                    Some(Length::Value { value, dots: 0 }) => value,
                    _ => {
                        self.error(
                            "no-value",
                            "the first grace note in braces says a value without a dot, as grace{D5/8}",
                        );
                        otofu_model::NoteValue::Eighth
                    }
                };
                let (notes, mut around) = chord_of(heads);
                let mut grace = Grace {
                    id: Id::UNASSIGNED,
                    notes,
                    value,
                    slash: group.slash,
                    staff_shift: 0,
                };
                for mark in &token.marks {
                    match mark {
                        Mark::Tie => around.tied.fill(true),
                        Mark::SlurEnd => around.slur_ends += 1,
                        Mark::SlurStart => around.slur_starts += 1,
                        Mark::Staff(staff) => grace.staff_shift = self.shift(*staff),
                        _ => self.error("bad-mark", "a grace note takes ~ ( ) and !staff= alone"),
                    }
                }
                chord.graces.push(grace);
                arounds.push(around);
            }
        }
        arounds
    }

    /// How many staves below its own a note drawn on `staff` of its part is.
    fn shift(&mut self, staff: usize) -> i8 {
        if staff > self.on.staves {
            self.error(
                "bad-mark",
                format!("!staff={staff}: the part has {} staves", self.on.staves),
            );
            return 0;
        }
        i8::try_from(staff as isize - 1 - self.on.staff as isize).unwrap_or(0)
    }

    /// Words and dynamics, which a note and a rest take alike.
    fn word_mark(&self, mark: &Mark) -> Option<Direction> {
        Some(match mark {
            Mark::Dynamic(name) => direction(DirectionKind::Dynamic(name.clone())),
            Mark::Text(text) => Direction {
                // Under a sung staff are the lyrics.
                placement: (!self.on.sung).then_some(Placement::Below),
                ..direction(words(text, true, false))
            },
            Mark::Tech(text) => direction(words(text, false, false)),
            _ => return None,
        })
    }

    fn chord_mark(
        &mut self,
        mark: &Mark,
        chord: &mut Chord,
        around: &mut Around,
        lines: &mut Vec<Mark>,
    ) {
        if let Some(direction) = self.word_mark(mark) {
            chord.directions.push(direction);
            return;
        }
        match mark {
            Mark::Tie => around.tied.fill(true),
            Mark::SlurEnd => around.slur_ends += 1,
            Mark::SlurStart => around.slur_starts += 1,
            Mark::Start(_) | Mark::End { .. } | Mark::PedalChange => lines.push(mark.clone()),
            Mark::Articulation(articulation) => {
                if !chord.articulations.contains(articulation) {
                    chord.articulations.push(*articulation);
                }
            }
            Mark::Ornament(kind) => {
                if chord.ornament.is_some() {
                    self.error("bad-mark", "a note has one ornament");
                }
                chord.ornament = Some(Ornament {
                    kind: *kind,
                    placement: None,
                    accidental_above: None,
                    accidental_below: None,
                });
            }
            Mark::Fermata => chord.fermata = Some(fermata()),
            Mark::Arpeggio => chord.arpeggio = Some(Arpeggio::Rolled { direction: None }),
            Mark::Tremolo(strokes) => {
                chord.tremolo = Some(Tremolo {
                    strokes: *strokes,
                    alternates_with_next: false,
                });
            }
            Mark::Finger(fingers) => {
                if fingers.len() > chord.notes.len() {
                    self.error("bad-mark", "more fingers than the chord has notes");
                }
                for (note, finger) in chord.notes.iter_mut().zip(fingers) {
                    note.fingering = (!finger.is_empty()).then(|| Fingering {
                        text: finger.clone(),
                        placement: None,
                    });
                }
            }
            Mark::Staff(staff) => chord.staff_shift = self.shift(*staff),
            Mark::Dynamic(_) | Mark::Text(_) | Mark::Tech(_) => {}
        }
    }

    fn rest_mark(&mut self, mark: &Mark, rest: &mut Rest, lines: &mut Vec<Mark>) {
        if let Some(direction) = self.word_mark(mark) {
            rest.directions.push(direction);
            return;
        }
        match mark {
            Mark::Start(_) | Mark::End { .. } | Mark::PedalChange => lines.push(mark.clone()),
            Mark::Fermata => rest.fermata = Some(fermata()),
            _ => self.error(
                "bad-mark",
                "a rest takes no tie, slur, articulation, ornament, finger or staff",
            ),
        }
    }
}

fn fermata() -> Fermata {
    Fermata {
        shape: FermataShape::Normal,
        placement: None,
    }
}

/// The notes of a chord from the lowest up, with what each asks for.
fn chord_of(heads: &[form::Head]) -> (Vec<Note>, Around) {
    let mut heads = heads.to_vec();
    heads.sort_by_key(|head| drums::order((head.pitch, head.drum)));
    let around = Around {
        tied: heads.iter().map(|head| head.tie).collect(),
        signs: heads
            .iter()
            .map(|head| (head.sign, head.sign_named))
            .collect(),
        ..Around::default()
    };
    let notes = heads.iter().map(drums::note).collect();
    (notes, around)
}

/// A length counted in beats of the metre, as `2 1/2`.
fn mixed(length: Beats, time: &TimeSignature) -> String {
    let count = length * i64::from(time.beat_type().max(1));
    let (whole, rest) = (count.to_integer(), count.fract());
    let fraction = format!("{}/{}", rest.numer(), rest.denom());
    match (whole, *rest.numer()) {
        (_, 0) => whole.to_string(),
        (0, _) => fraction,
        _ => format!("{whole} {fraction}"),
    }
}

fn one_beat(length: Beats, time: &TimeSignature) -> bool {
    length * i64::from(time.beat_type().max(1)) <= Beats::from_integer(1)
}

fn beats(length: Beats, time: &TimeSignature) -> String {
    let unit = match one_beat(length, time) {
        true => "beat",
        false => "beats",
    };
    format!("{} {unit}", mixed(length, time))
}

/// The transposition of a part that sounds `interval` from what is written.
pub(crate) fn transpose_of(interval: Interval) -> Option<Transpose> {
    let steps = interval.number.saturating_sub(1);
    let (simple, octaves) = ((steps % 7) as i8, (steps / 7) as i8);
    let perfect = matches!(simple, 0 | 3 | 4);
    let major = [0, 2, 4, 5, 7, 9, 11][simple as usize];
    let semitones: i8 = major
        + match interval.quality {
            'm' => -1,
            'A' => 1,
            'd' if perfect => -1,
            'd' => -2,
            _ => 0,
        };
    let sign = if interval.down { -1 } else { 1 };
    let transpose = Transpose {
        chromatic: sign * semitones,
        diatonic: sign * simple,
        octave_change: sign * octaves,
    };
    (transpose != Transpose::default()).then_some(transpose)
}

/// What to say of an `instrument:` line under the first bar.
pub(crate) fn first_bar_switch(part: &str, instrument: Option<Instrument>) -> String {
    let instrument = form::instrument_name(instrument.unwrap_or(Instrument::Oboe));
    format!(
        "the first bar takes no instrument line: what plays from the start is the part's own, \
         so write part {part} instrument={}",
        form::quoted(&instrument)
    )
}

/// Why a change of instrument that moves notes between drums and pitches is
/// refused.
pub(crate) const PERCUSSION_SWITCH: &str = "bars with notes do not change to or from percussion; \
     empty them in an edit before this one";

/// The change that the line `spec` states for the part at `at`, where `before`
/// is what plays up to its bar and `heard` the instrument of that. What the line
/// leaves out is what an editor's change would state, so that `show` writes only
/// what differs from that.
pub(crate) fn switch_said(
    score: &Score,
    at: usize,
    before: &InstrumentSwitch,
    heard: Option<Instrument>,
    spec: &SwitchSpec,
) -> InstrumentSwitch {
    let part = &score.parts[at];
    let (transpose, short) = match spec.instrument {
        // A line without a name says its `sounds=`.
        None => (None, None),
        // What plays before goes on. A change that names no instrument and
        // sounds otherwise than the part is not taken for the one its name
        // would tell.
        Some(named)
            if heard == Some(named)
                && (before.instrument.is_some() || before.transpose == part.transpose) =>
        {
            (before.transpose, before.short.clone())
        }
        // A way back prints the part's short name, whatever that comes to be.
        Some(named) if part.instrument.or_else(|| played(score, at)) == Some(named) => {
            (part.transpose, None)
        }
        Some(named) => {
            let language = rules::name_language(score, Some(named), NameLanguage::English);
            let row = named.row();
            (row.transpose, Some(row.short_name(language).to_owned()))
        }
    };
    InstrumentSwitch {
        instrument: spec.instrument,
        transpose: spec.sounds.map_or(transpose, transpose_of),
        short: spec.short.clone().unwrap_or(short),
    }
}

/// Whether two changes of the part print one short name, as the engine tells
/// them apart: none is not an empty one.
pub(crate) fn same_short(part: &Part, one: &InstrumentSwitch, other: &InstrumentSwitch) -> bool {
    let own = part
        .abbreviation_display
        .as_deref()
        .or(part.abbreviation.as_deref());
    one.short.as_deref().or(own) == other.short.as_deref().or(own)
}

struct PartDraft {
    id: String,
    name: Option<String>,
    short: Option<String>,
    clefs: Vec<Clef>,
    transpose: Option<Transpose>,
    instrument: Option<Instrument>,
    /// Its line was not all read, so its staves are not known.
    broken: bool,
}

#[derive(Default)]
struct BarDraft<'a> {
    number: u32,
    /// Named by its position in the script.
    by_position: bool,
    line: usize,
    short: bool,
    items: Vec<(&'a Item, usize)>,
    voices: Vec<VoiceLine<'a>>,
    lyrics: Vec<LyricLine<'a>>,
    chords: Vec<ChordLine<'a>>,
    /// The `instrument:` lines, by part.
    switches: Vec<(usize, &'a SwitchSpec)>,
}

/// Where a staff line stands, all counted from 0 but the voice.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct At {
    pub part: usize,
    pub staff: usize,
    pub voice: u8,
}

struct VoiceLine<'a> {
    at: At,
    tokens: &'a [Token],
    line: usize,
}

struct LyricLine<'a> {
    at: At,
    verse: u8,
    syllables: &'a [Syllable],
    line: usize,
}

struct ChordLine<'a> {
    at: At,
    chords: &'a [ChordName],
    line: usize,
}

struct Drafts<'a> {
    info: ScoreInfo,
    parts: Vec<PartDraft>,
    groups: Vec<PartGroup>,
    bars: Vec<BarDraft<'a>>,
}

/// A note or rest of the score, and what its line says reaches from it.
pub(crate) struct Element<'a> {
    pub bar: usize,
    pub voice: usize,
    pub event: usize,
    pub grace: Option<usize>,
    pub onset: Beats,
    pub length: Beats,
    pub line: Option<usize>,
    pub pitches: Vec<Tone>,
    pub around: Option<&'a Around>,
    pub lines: &'a [Mark],
}

/// What a voice line has become, by bar and staff.
struct Written {
    line: usize,
    events: Vec<(Around, Vec<Around>, Vec<Mark>)>,
}

/// What joins notes, by the places of its ends.
pub(crate) struct Curve {
    pub kind: SpannerKind,
    pub from: Spot,
    pub to: Spot,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Spot {
    pub part: usize,
    pub staff: usize,
    pub bar: usize,
    pub voice: usize,
    pub event: usize,
    pub grace: Option<usize>,
    /// A note of a chord, for a tie; the chord itself otherwise.
    pub note: Option<usize>,
}

/// An octave line, a hairpin or a pedal with both its ends.
pub(crate) struct Joined {
    pub line: LineKind,
    pub from: Spot,
    pub to: Spot,
    /// The bar and moment it starts at, and those it ends at.
    pub starts: (usize, Beats),
    pub ends: (usize, Beats),
    /// How far past the onset of its last note a hairpin or pedal ends.
    pub offset: Beats,
    /// Tells hairpins that overlap apart.
    pub number: u8,
    /// Whether the pedal changes on the way.
    pub changed: bool,
}

/// What the line marks of a staff join, and where its pedal changes.
#[derive(Default)]
pub(crate) struct Lines {
    pub joined: Vec<Joined>,
    /// Each with its moment and how many lines had been joined before it.
    pub changes: Vec<(Spot, (usize, Beats), usize)>,
}

impl Element<'_> {
    pub fn spot(&self, part: usize, staff: usize, note: Option<usize>) -> Spot {
        Spot {
            part,
            staff,
            bar: self.bar,
            voice: self.voice,
            event: self.event,
            grace: self.grace,
            note,
        }
    }
}

struct Assembly<'a> {
    findings: Vec<Finding>,
    drafts: &'a Drafts<'a>,
    score: Score,
    /// The metre of each bar.
    times: Vec<TimeSignature>,
    /// The concert key in force in each bar.
    concerts: Vec<i8>,
    /// How long each bar is, which in a short one is less than its metre.
    lengths: Vec<Beats>,
    written: HashMap<(usize, At), Written>,
    /// The bars of a staff with a line that was not all read, by part, staff
    /// and bar. What may be missing there is not asked for elsewhere.
    broken: HashSet<(usize, usize, usize)>,
    curves: Vec<Curve>,
    /// The notes a tie leads to.
    reached: HashSet<Spot>,
}

fn assemble(
    script: &Script,
    broken_lines: &HashSet<usize>,
    metre_lost: Option<usize>,
) -> Result<Score, Vec<Finding>> {
    let mut findings = Vec::new();
    let drafts = draft(script, broken_lines, &mut findings);
    let mut assembly = Assembly {
        findings,
        drafts: &drafts,
        score: Score::new(),
        times: Vec::new(),
        concerts: Vec::new(),
        lengths: Vec::new(),
        written: HashMap::new(),
        broken: HashSet::new(),
        curves: Vec::new(),
        reached: HashSet::new(),
    };
    if !assembly.drafts.parts.is_empty() {
        assembly.measures(broken_lines, metre_lost);
        assembly.bar_marks();
        assembly.chord_names();
        assembly.joins();
        assembly.lyrics();
    }
    if !assembly.findings.is_empty() {
        let mut findings = assembly.findings;
        findings.sort_by_key(|finding| finding.line);
        return Err(findings);
    }
    Ok(assembly.finish())
}

fn script_error(code: &'static str, line: usize, message: impl Into<String>) -> Finding {
    let mut finding = Finding::error(code, message);
    // A script that was not read from text has no lines to name.
    finding.line = (line > 0).then_some(line);
    finding
}

/// Whether a bracket over the parts `first..end` is one over singers, which has
/// no bar lines through it. No line of the form says so.
pub(crate) fn over_singers(score: &Score, first: usize, end: usize) -> bool {
    rules::brackets(score)
        .iter()
        .any(|drawn| !drawn.barline && (drawn.first, drawn.end) == (first, end))
}

/// Gives each part of an instrument the names its line does not say, in the
/// language of the names that other lines do say. An empty name is none.
fn name_parts(parts: &mut [PartDraft]) {
    let named = Score {
        parts: parts
            .iter()
            .map(|part| Part {
                name: part.name.clone(),
                instrument: part.instrument,
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    for part in parts {
        if let Some(instrument) = part.instrument {
            let language = rules::name_language(&named, Some(instrument), NameLanguage::English);
            let table = NewPart::of(instrument, language);
            part.name = part.name.take().or(table.name);
            part.short = part.short.take().or(table.short);
        }
        part.name.take_if(|name| name.is_empty());
        part.short.take_if(|short| short.is_empty());
    }
}

/// Sorts the statements of `script` into parts and bars.
fn draft<'a>(
    script: &'a Script,
    broken_lines: &HashSet<usize>,
    findings: &mut Vec<Finding>,
) -> Drafts<'a> {
    let mut drafts = Drafts {
        info: ScoreInfo::default(),
        parts: Vec::new(),
        groups: Vec::new(),
        bars: Vec::new(),
    };
    let mut groups = Vec::new();
    let mut current: Option<usize> = None;
    let mut early = false;
    for line in &script.lines {
        let number = line.number;
        match &line.statement {
            Statement::Header { field, value } => {
                let info = &mut drafts.info;
                let held = match field {
                    Field::Title => &mut info.title,
                    Field::Subtitle => &mut info.subtitle,
                    Field::Composer => &mut info.composer,
                    Field::Arranger => &mut info.arranger,
                    Field::Lyricist => &mut info.lyricist,
                    Field::Copyright => &mut info.copyright,
                };
                held.clone_from(value);
            }
            Statement::Part { id, part } => {
                if !drafts.bars.is_empty() {
                    findings.push(script_error(
                        "bad-item",
                        number,
                        "part lines come before the first bar",
                    ));
                    continue;
                }
                if drafts.parts.iter().any(|held| held.id == *id) {
                    findings.push(script_error(
                        "bad-item",
                        number,
                        format!("there is already a part {id}; each part has an id of its own"),
                    ));
                    continue;
                }
                let Some(part) = part else {
                    findings.push(script_error(
                        "bad-item",
                        number,
                        "none takes a part out of a score that exists; leave the part line away",
                    ));
                    continue;
                };
                // What the line leaves out is filled in once every part is
                // known: the names follow the language of the others.
                let mut draft = PartDraft {
                    id: id.clone(),
                    name: part.name.clone(),
                    short: None,
                    clefs: Vec::new(),
                    transpose: None,
                    instrument: None,
                    broken: broken_lines.contains(&number),
                };
                let mut sounds = None;
                for item in &part.items {
                    match item {
                        PartItem::Clefs(clefs) => draft.clefs.clone_from(clefs),
                        PartItem::Short(short) => draft.short = Some(short.clone()),
                        PartItem::Sounds(interval) => sounds = Some(transpose_of(*interval)),
                        PartItem::Instrument(instrument) => draft.instrument = Some(*instrument),
                        PartItem::Before(_) => findings.push(script_error(
                            "bad-item",
                            number,
                            "before= adds to a score that exists; write the part lines in their order",
                        )),
                    }
                }
                let row = draft.instrument.map(Instrument::row);
                if draft.clefs.is_empty() {
                    draft.clefs = row.map_or(&[Clef::TREBLE][..], |row| row.clefs).to_vec();
                }
                draft.transpose = sounds.unwrap_or_else(|| row.and_then(|row| row.transpose));
                drafts.parts.push(draft);
            }
            Statement::Group {
                symbol,
                first,
                last,
                name,
            } => groups.push((*symbol, format!("{first}-{last}"), name.clone(), number)),
            Statement::Bar { bar, short, items } => {
                let next = drafts.bars.last().map(|bar| bar.number.saturating_add(1));
                let found = match *bar {
                    BarRef::Number(wanted) => {
                        drafts.bars.iter().position(|bar| bar.number == wanted)
                    }
                    BarRef::Position(position) => {
                        (position <= drafts.bars.len()).then(|| position - 1)
                    }
                };
                let index = found.unwrap_or_else(|| {
                    let (given, fits) = match *bar {
                        BarRef::Number(wanted) => (
                            wanted,
                            next.map_or(wanted <= 1, |next| wanted == next),
                        ),
                        BarRef::Position(position) => {
                            (next.unwrap_or(1), position == drafts.bars.len() + 1)
                        }
                    };
                    if !fits {
                        let message = match next {
                            Some(next) => format!(
                                "bar {next} comes next, not bar {bar}; a bar that rests is its bar line alone"
                            ),
                            None => "bars count from 1, or from 0 for a pickup".to_string(),
                        };
                        findings.push(script_error("bar-order", number, message));
                    }
                    drafts.bars.push(BarDraft {
                        number: given,
                        by_position: matches!(bar, BarRef::Position(_)),
                        line: number,
                        ..BarDraft::default()
                    });
                    drafts.bars.len() - 1
                });
                current = Some(index);
                drafts.bars[index].short |= short;
                drafts.bars[index]
                    .items
                    .extend(items.iter().map(|item| (item, number)));
            }
            Statement::Voice { staff, voice, .. } | Statement::Lyrics { staff, voice, .. } => {
                let held = staff_line(
                    &mut drafts,
                    current,
                    staff,
                    *voice,
                    number,
                    findings,
                    &mut early,
                );
                let Some((bar, at)) = held else { continue };
                let bar = &mut drafts.bars[bar];
                let mut repeated = None;
                match &line.statement {
                    Statement::Voice { events, .. } => {
                        repeated = bar
                            .voices
                            .iter()
                            .find(|held| held.at == at)
                            .map(|held| held.line);
                        if repeated.is_none() {
                            bar.voices.push(VoiceLine {
                                at,
                                tokens: events,
                                line: number,
                            });
                        }
                    }
                    Statement::Lyrics {
                        verse, syllables, ..
                    } => {
                        repeated = bar
                            .lyrics
                            .iter()
                            .find(|held| held.at == at && held.verse == *verse)
                            .map(|held| held.line);
                        if repeated.is_none() {
                            bar.lyrics.push(LyricLine {
                                at,
                                verse: *verse,
                                syllables,
                                line: number,
                            });
                        }
                    }
                    _ => {}
                }
                if let Some(first) = repeated {
                    findings.push(script_error(
                        "voice-repeated",
                        number,
                        format!(
                            "bar {} already has this line (line {first}): is a bar line missing \
                             above this one? If not, it is sent twice, or is a second voice (v2), \
                             the lower staff of a piano (P1.2) or a second verse (lyrics2)",
                            bar.number
                        ),
                    ));
                }
            }
            Statement::Chords { staff, chords } => {
                let held = staff_line(&mut drafts, current, staff, 1, number, findings, &mut early);
                let Some((bar, at)) = held else { continue };
                let bar = &mut drafts.bars[bar];
                if bar.chords.iter().any(|held| held.at == at) {
                    findings.push(script_error(
                        "voice-repeated",
                        number,
                        "the bar already has chord names for this staff; put them on one line",
                    ));
                    continue;
                }
                bar.chords.push(ChordLine {
                    at,
                    chords,
                    line: number,
                });
            }
            Statement::Instrument { part, switch } => {
                let Some(index) = current else {
                    if !std::mem::replace(&mut early, true) {
                        findings.push(script_error(
                            "bar-order",
                            number,
                            "a line of music stands under its bar: write its bar line before it",
                        ));
                    }
                    continue;
                };
                let Some(at) = drafts.parts.iter().position(|held| held.id == *part) else {
                    let ids: Vec<&str> = drafts.parts.iter().map(|part| part.id.as_str()).collect();
                    let message = format!(
                        "there is no part {part}; the parts are: {}",
                        ids.join(", ")
                    );
                    findings.push(script_error("part-unknown", number, message));
                    continue;
                };
                if index == 0 {
                    let named = switch.as_ref().and_then(|switch| switch.instrument);
                    let message = first_bar_switch(part, named);
                    findings.push(script_error("bad-item", number, message));
                    continue;
                }
                // A new score has no change for `-` to take off.
                let Some(switch) = switch else {
                    continue;
                };
                let bar = &mut drafts.bars[index];
                if bar.switches.iter().any(|held| held.0 == at) {
                    let message = "the bar already has an instrument line for this part";
                    findings.push(script_error("voice-repeated", number, message));
                    continue;
                }
                bar.switches.push((at, switch));
            }
            Statement::Verb(verb) => findings.push(script_error(
                "unknown-line",
                number,
                format!(
                    "{} changes a score that exists, which new does not do; write the bars themselves",
                    verb.word()
                ),
            )),
            Statement::Comment(_) => {}
        }
    }

    name_parts(&mut drafts.parts);
    let known: Vec<&str> = drafts.parts.iter().map(|part| part.id.as_str()).collect();
    for (symbol, range, name, line) in groups {
        // Ids may hold dashes themselves.
        let ends = range.match_indices('-').find_map(|(at, _)| {
            let index = |id| known.iter().position(|&held| held == id);
            Some((index(&range[..at])?, index(&range[at + 1..])?))
        });
        match ends {
            Some((first, last)) if first <= last => drafts.groups.push(PartGroup {
                id: Id::UNASSIGNED,
                first,
                end: last + 1,
                symbol,
                name,
                abbreviation: None,
                barline: symbol != GroupSymbol::Line,
            }),
            _ => findings.push(script_error(
                "part-unknown",
                line,
                format!(
                    "{range} is not a run of parts from the upper to the lower; the parts are: {}",
                    known.join(", ")
                ),
            )),
        }
    }
    if drafts.parts.is_empty() {
        findings.push(script_error(
            "no-part",
            0,
            "no part: name the parts before the first bar, as part P1 \"Piano\" clefs=treble,bass",
        ));
    } else if drafts.bars.is_empty() && !early {
        findings.push(script_error(
            "bar-order",
            0,
            "no bar: each bar starts with a bar line, the first as bar 1",
        ));
    }
    drafts
}

/// The bar a staff line belongs to and the staff it names.
fn staff_line(
    drafts: &mut Drafts,
    current: Option<usize>,
    staff: &StaffRef,
    voice: u8,
    line: usize,
    findings: &mut Vec<Finding>,
    early: &mut bool,
) -> Option<(usize, At)> {
    let Some(current) = current else {
        if !*early {
            findings.push(script_error(
                "bar-order",
                line,
                "a line of music stands under its bar: write bar 1 before it",
            ));
        }
        *early = true;
        return None;
    };
    // Without a part line nothing is known, which has been said.
    if drafts.parts.is_empty() {
        return None;
    }
    let index = |id: &str| drafts.parts.iter().position(|part| part.id == id);
    // A part may be called something that ends like a voice number.
    let suffixed = (staff.staff.is_none() && voice > 1)
        .then(|| index(&format!("{}v{voice}", staff.part)))
        .flatten();
    let (part, voice) = match suffixed {
        Some(part) => (part, 1),
        None => match index(&staff.part) {
            Some(part) => (part, voice),
            None => {
                let known: Vec<&str> = drafts.parts.iter().map(|part| part.id.as_str()).collect();
                findings.push(script_error(
                    "part-unknown",
                    line,
                    format!(
                        "there is no part {}; the parts are: {}",
                        staff.part,
                        known.join(", ")
                    ),
                ));
                return None;
            }
        },
    };
    let held = &drafts.parts[part];
    let staves = held.clefs.len();
    let found = match staff.staff {
        None => (staves == 1).then_some(0),
        Some(number) => (1..=staves).contains(&number).then(|| number - 1),
    };
    let Some(staff) = found else {
        if !held.broken {
            let names: Vec<String> = (1..=staves)
                .map(|staff| format!("{}.{staff}", held.id))
                .collect();
            findings.push(script_error(
                "staff-unknown",
                line,
                format!(
                    "{} has {staves} {}: write {}",
                    held.id,
                    if staves == 1 { "staff" } else { "staves" },
                    names.join(" or ")
                ),
            ));
        }
        return None;
    };
    Some((current, At { part, staff, voice }))
}

impl Assembly<'_> {
    /// An error of the line `line` in the bar at `bar`, on a voice where one
    /// is meant.
    fn error(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        bar: usize,
        at: Option<At>,
        line: Option<usize>,
    ) -> &mut Finding {
        let finding = script_error(code, line.unwrap_or(0), message);
        self.place(finding, bar, at)
    }

    fn place(&mut self, mut finding: Finding, bar: usize, at: Option<At>) -> &mut Finding {
        let draft = &self.drafts.bars[bar];
        finding.bar = Some(draft.number);
        finding.position = Some(bar + 1);
        finding.by_position = draft.by_position;
        if let Some(at) = at {
            finding.part = Some(self.drafts.parts[at.part].id.clone());
            finding.staff = Some(at.staff + 1);
            finding.voice = Some(at.voice);
        }
        self.findings.push(finding);
        self.findings.last_mut().expect("just pushed")
    }

    /// The parts with a measure for every bar: attributes and voices.
    fn measures(&mut self, broken_lines: &HashSet<usize>, metre_lost: Option<usize>) {
        let sung: HashSet<(usize, usize)> = self
            .drafts
            .bars
            .iter()
            .flat_map(|bar| &bar.lyrics)
            .map(|line| (line.at.part, line.at.staff))
            .collect();
        self.score.parts = self
            .drafts
            .parts
            .iter()
            .map(|part| Part {
                source_id: part.id.clone(),
                name: part.name.clone(),
                abbreviation: part.short.clone(),
                transpose: part.transpose,
                instrument: part.instrument,
                staves: part.clefs.iter().map(|_| Staff::new(Vec::new())).collect(),
                ..Part::default()
            })
            .collect();

        let mut time = TimeSignature::new(4, 4);
        let mut key = 0;
        // Whether the clef in force on each staff of each part is percussion.
        let mut percussion: Vec<Vec<bool>> = self
            .drafts
            .parts
            .iter()
            .map(|part| {
                part.clefs
                    .iter()
                    .map(|clef| clef.shape == ClefShape::Percussion)
                    .collect()
            })
            .collect();
        let bars = &self.drafts.bars;
        for (index, bar) in bars.iter().enumerate() {
            let mut stated_time = (index == 0).then(|| time.clone());
            let mut stated_key = (index == 0).then_some(key);
            for &(item, _) in &bar.items {
                match &item.value {
                    ItemValue::Time(said) => {
                        if *said != time || index == 0 {
                            stated_time = Some(said.clone());
                        }
                        time = said.clone();
                    }
                    ItemValue::Key(said) => {
                        if *said != key || index == 0 {
                            stated_key = Some(*said);
                        }
                        key = *said;
                    }
                    _ => {}
                }
            }
            self.times.push(time.clone());
            self.concerts.push(key);

            // An instrument line turns its bar to drums or back, on every staff
            // of its part.
            for &(at, spec) in &bar.switches {
                if let Some(instrument) = spec.instrument {
                    percussion[at].fill(instrument.is_drums());
                }
            }

            // A clef that opens a line is the bar's, for every voice of it.
            for line in &bar.voices {
                if let Some(Token::Clef(clef)) = line.tokens.first() {
                    percussion[line.at.part][line.at.staff] = clef.shape == ClefShape::Percussion;
                }
            }

            // Each voice starts the bar under that, whatever another changes to.
            let at_start = percussion.clone();

            // The lines of the bar, laid out, and the findings of each.
            let mut laid = Vec::new();
            for line in &bar.voices {
                let at = line.at;
                let on = Staffing {
                    staff: at.staff,
                    staves: self.drafts.parts[at.part].clefs.len(),
                    sung: sung.contains(&(at.part, at.staff)),
                };
                let mut findings = Vec::new();
                let mut voice = lay(line.tokens, &time, on, &mut findings);
                let mut held = at_start[at.part][at.staff];
                if let Some(message) = drums::misplaced(line.tokens, &mut held, false) {
                    findings.push(Finding::error("drum-staff", message));
                }
                if held != at_start[at.part][at.staff] {
                    percussion[at.part][at.staff] = held;
                }
                if broken_lines.contains(&line.line) {
                    voice.broken = true;
                    self.broken.insert((at.part, at.staff, index));
                    findings.clear();
                }
                laid.push((line, voice, findings));
            }

            // A clef is the staff's, so it is written where the music of the
            // staff is read from: on its first voice.
            let mut misplaced = Vec::new();
            for (line, voice, _) in &laid {
                let first = laid
                    .iter()
                    .filter(|(other, ..)| {
                        (other.at.part, other.at.staff) == (line.at.part, line.at.staff)
                    })
                    .min_by_key(|(other, ..)| other.at.voice);
                let Some((first, held, _)) = first else {
                    continue;
                };
                if first.at.voice == line.at.voice {
                    continue;
                }
                let said = clefs(voice, &time);
                if said.iter().any(|clef| !clefs(held, &time).contains(clef)) {
                    misplaced.push((line.at, line.line));
                }
            }
            for (at, line) in misplaced {
                self.error("bad-mark", CLEF_ON_FIRST, index, Some(at), Some(line));
            }

            // Voices that rest the whole bar say nothing of a short one.
            let metre = time.measure_length();
            let longest = laid
                .iter()
                .filter(|(line, voice, _)| !voice.broken && !whole_rest(line.tokens))
                .map(|(_, voice, _)| voice.length)
                .max()
                .filter(|&longest| longest > Beats::from_integer(0));
            let expected = match longest {
                // Free time has no metre to say how long a bar is.
                Some(longest) if !time.is_printed() => longest,
                Some(longest) if bar.short => longest.min(metre),
                _ => metre,
            };
            self.lengths.push(expected);
            let measured = time.is_printed() && metre_lost.is_none_or(|lost| bar.line < lost);

            for (part, held) in self.score.parts.iter_mut().enumerate() {
                for (staff, held) in held.staves.iter_mut().enumerate() {
                    let draft = &self.drafts.parts[part];
                    let clef = draft.clefs[staff];
                    let mut measure = Measure::new(bar.number);
                    if index == 0 {
                        measure.attributes.clef = Some(clef);
                    }
                    measure.attributes = MeasureAttributes {
                        time: stated_time.clone(),
                        key: stated_key
                            .filter(|_| clef.shape != ClefShape::Percussion)
                            .map(|concert| {
                                let concert = Key::Fifths(concert);
                                draft
                                    .transpose
                                    .map_or(concert.clone(), |by| by.written_key(&concert))
                            }),
                        ..measure.attributes
                    };
                    held.measures.push(measure);
                }
            }

            let staff_longest: HashMap<(usize, usize), Beats> = laid
                .iter()
                .map(|(line, voice, _)| ((line.at.part, line.at.staff), voice.length))
                .fold(HashMap::new(), |mut longest, (staff, length)| {
                    let held = longest.entry(staff).or_insert(length);
                    *held = (*held).max(length);
                    longest
                });
            for (line, voice, findings) in laid {
                let at = line.at;
                for mut finding in findings {
                    finding.line = (line.line > 0).then_some(line.line);
                    self.place(finding, index, Some(at));
                }
                let length = voice.length;
                if measured && !voice.broken && !line.tokens.is_empty() && length != expected {
                    let finding = length_finding(
                        length,
                        expected,
                        &time,
                        bar.short,
                        length == staff_longest[&(at.part, at.staff)],
                        index == 0,
                    );
                    if let Some(finding) = finding {
                        let finding = Finding {
                            line: (line.line > 0).then_some(line.line),
                            ..finding
                        };
                        self.place(finding, index, Some(at));
                    }
                }

                let measure = &mut self.score.parts[at.part].staves[at.staff].measures[index];
                if voice.clef.is_some() {
                    measure.attributes.clef = voice.clef;
                }
                if voice.closing_clef.is_some() {
                    if index + 1 == bars.len() {
                        measure.closing_clef = voice.closing_clef;
                    } else {
                        self.error(
                            "bad-mark",
                            "no note follows clef=; put it on the line of the next bar",
                            index,
                            Some(at),
                            Some(line.line),
                        );
                        continue;
                    }
                }
                if voice.events.is_empty() {
                    continue;
                }
                let mut events = Vec::new();
                let mut written = Vec::new();
                for laid in voice.events {
                    events.push(laid.event);
                    written.push((laid.around, laid.graces, laid.lines));
                }
                self.score.parts[at.part].staves[at.staff].measures[index]
                    .voices
                    .push(Voice {
                        number: at.voice,
                        events,
                    });
                self.written.insert(
                    (index, at),
                    Written {
                        line: line.line,
                        events: written,
                    },
                );
            }

            // A staff that no line says anything of rests.
            let rests = if expected == metre || !time.is_printed() {
                vec![Duration::Measure]
            } else {
                // The rests of a pickup lead up to the bar line.
                let from = match index {
                    0 => metre - expected,
                    _ => Beats::from_integer(0),
                };
                time.rests(from, expected)
            };
            for staff in self
                .score
                .parts
                .iter_mut()
                .flat_map(|part| &mut part.staves)
            {
                let measure = &mut staff.measures[index];
                measure.voices.sort_by_key(|voice| voice.number);
                if measure.voices.is_empty() {
                    let mut voice = Voice::new(1);
                    voice.events = rests
                        .iter()
                        .map(|&duration| Event::Rest(Rest::new(duration)))
                        .collect();
                    measure.voices.push(voice);
                }
            }
        }
    }

    /// Hangs `direction` at `moment` of the bar on an event of a staff.
    fn hang(
        &mut self,
        part: usize,
        staff: usize,
        bar: usize,
        moment: Beats,
        direction: Direction,
        first: usize,
    ) {
        let time = &self.times[bar];
        let measure = &mut self.score.parts[part].staves[staff].measures[bar];
        let host = measure
            .voices
            .iter()
            .enumerate()
            .flat_map(|(voice, held)| {
                let mut onset = Beats::from_integer(0);
                held.events
                    .iter()
                    .enumerate()
                    .map(move |(event, held_event)| {
                        let start = onset;
                        onset += held_event.whole_notes(time);
                        (
                            host_rank(start, onset, held.number, moment),
                            voice,
                            event,
                            start,
                        )
                    })
            })
            .min_by_key(|&(rank, ..)| rank);
        if let Some((_, voice, event, onset)) = host {
            let list = measure.voices[voice].events[event].directions_mut();
            let direction = Direction {
                offset: moment - onset,
                ..direction
            };
            let at = first.min(list.len());
            list.insert(at, direction);
        }
    }

    /// The marks of the bar lines that stand over the top staff.
    fn bar_marks(&mut self) {
        let drafts = self.drafts;
        for (bar, draft) in drafts.bars.iter().enumerate() {
            let (time, length) = (self.times[bar].clone(), self.lengths[bar]);
            let mut marks: Vec<(Beats, u8, Direction)> = Vec::new();
            for &(item, line) in &draft.items {
                if bar == 0 && matches!(item.value, ItemValue::Break(Some(_))) {
                    self.error("bad-item", FIRST_BAR_BREAK, bar, None, Some(line));
                }
                let moment = match item.beat == Beats::from_integer(0) {
                    true => length,
                    false => (item.beat - 1) / i64::from(time.beat_type().max(1)),
                };
                let Some((rank, mark)) = score_mark(&item.value, moment == length) else {
                    continue;
                };
                let in_words =
                    matches!(&item.value, ItemValue::Sign(Some(sign)) if sign.words().is_some());
                if moment > length || moment == length && !in_words {
                    let message = format!(
                        "{}@{} is past the bar, which has {}",
                        item.value.word(),
                        place::beat_number(item.beat),
                        beats(length, &time)
                    );
                    self.error("beat-range", message, bar, None, Some(line));
                    continue;
                }
                marks.push((moment, rank, mark));
            }
            // Tempo words stand right before their metronome mark.
            marks.sort_by_key(|&(moment, rank, _)| (moment, rank));
            for (moment, _, mark) in marks.into_iter().rev() {
                self.hang(0, 0, bar, moment, mark, 0);
            }
        }
    }

    fn chord_names(&mut self) {
        let drafts = self.drafts;
        for (bar, draft) in drafts.bars.iter().enumerate() {
            let (time, length) = (self.times[bar].clone(), self.lengths[bar]);
            for &ChordLine { at, chords, line } in &draft.chords {
                for chord in chords {
                    let moment = (chord.beat - 1) / i64::from(time.beat_type().max(1));
                    let harmony = Harmony::parse(&chord.name);
                    let problem = match &harmony {
                        None => Some((
                            "chord-name",
                            format!(
                                "\"{}\" is no chord name; write them as C, Am7, F#m7(b5), G7/B or N.C.",
                                chord.name
                            ),
                        )),
                        Some(_) if moment >= length => Some((
                            "beat-range",
                            format!(
                                "{}@{} is past the bar, which has {}",
                                chord.name,
                                place::beat_number(chord.beat),
                                beats(length, &time)
                            ),
                        )),
                        Some(_) => None,
                    };
                    if let Some((code, message)) = problem {
                        self.error(code, message, bar, Some(at), Some(line));
                        continue;
                    }
                    if let Some(harmony) = harmony {
                        let mark = direction(DirectionKind::Harmony(harmony));
                        self.hang(at.part, at.staff, bar, moment, mark, usize::MAX);
                    }
                }
            }
        }
    }

    /// The notes and rests of one staff in the order they are played, voice by
    /// voice.
    fn elements<'w>(
        score: &Score,
        times: &[TimeSignature],
        written: &'w HashMap<(usize, At), Written>,
        part: usize,
        staff: usize,
    ) -> BTreeMap<u8, Vec<Element<'w>>> {
        let mut voices: BTreeMap<u8, Vec<Element>> = BTreeMap::new();
        for (bar, measure) in score.parts[part].staves[staff].measures.iter().enumerate() {
            for (voice, held) in measure.voices.iter().enumerate() {
                let at = At {
                    part,
                    staff,
                    voice: held.number,
                };
                let line = written.get(&(bar, at));
                let elements = voices.entry(held.number).or_default();
                let mut onset = Beats::from_integer(0);
                for (event, held) in held.events.iter().enumerate() {
                    let said = line.and_then(|line| line.events.get(event));
                    let length = held.whole_notes(&times[bar]);
                    let element = |grace, pitches, around| Element {
                        bar,
                        voice,
                        event,
                        grace,
                        onset,
                        length,
                        line: line.map(|line| line.line),
                        pitches,
                        around,
                        lines: match (grace, said) {
                            (None, Some(said)) => &said.2,
                            _ => &[],
                        },
                    };
                    let pitches = |notes: &[Note]| notes.iter().map(drums::tone).collect();
                    match held {
                        Event::Chord(chord) => {
                            for (index, grace) in chord.graces.iter().enumerate() {
                                elements.push(element(
                                    Some(index),
                                    pitches(&grace.notes),
                                    said.and_then(|said| said.1.get(index)),
                                ));
                            }
                            elements.push(element(
                                None,
                                pitches(&chord.notes),
                                said.map(|said| &said.0),
                            ));
                        }
                        Event::Rest(_) => {
                            elements.push(element(None, Vec::new(), said.map(|said| &said.0)));
                        }
                    }
                    onset += length;
                }
            }
        }
        voices
    }

    /// Whether a line not all read, on a staff, may hold what a bar misses.
    fn unsure(&self, part: usize, staff: usize, within: impl Fn(usize) -> bool) -> bool {
        self.broken
            .iter()
            .any(|&(p, s, bar)| (p, s) == (part, staff) && within(bar))
    }

    /// Ties, slurs, octave lines, hairpins and pedals.
    fn joins(&mut self) {
        let mut hung: Vec<(Spot, Direction)> = Vec::new();
        let mut errors: Vec<Error> = Vec::new();
        let written = std::mem::take(&mut self.written);
        for part in 0..self.score.parts.len() {
            for staff in 0..self.score.parts[part].staves.len() {
                let voices = Self::elements(&self.score, &self.times, &written, part, staff);
                let mut found = Vec::new();
                for (&voice, elements) in &voices {
                    let at = At { part, staff, voice };
                    let error = |code, message, reach, element: &Element| Error {
                        code,
                        message,
                        at,
                        bar: element.bar,
                        onset: element.onset,
                        line: element.line,
                        reach,
                    };
                    ties(
                        at,
                        elements,
                        &mut self.curves,
                        &mut self.reached,
                        &mut found,
                        &error,
                    );
                    slurs(at, elements, &mut self.curves, &mut found, &error);
                }
                let paired = lines(part, staff, &voices, &mut found);
                let mut changes = paired.changes.into_iter().peekable();
                let pedal_change = || direction(DirectionKind::PedalChange);
                for (before, joined) in paired.joined.into_iter().enumerate() {
                    while let Some((spot, ..)) = changes.next_if(|change| change.2 <= before) {
                        hung.push((spot, pedal_change()));
                    }
                    if let LineKind::Octave(octaves) = joined.line {
                        self.curves.push(Curve {
                            kind: SpannerKind::OctaveLine { octaves },
                            from: joined.from,
                            to: joined.to,
                        });
                        continue;
                    }
                    let (start, stop) = line_ends(&joined);
                    hung.push((joined.from, start));
                    hung.push((joined.to, stop));
                }
                hung.extend(changes.map(|(spot, ..)| (spot, pedal_change())));
                found.retain(|error| {
                    !self.unsure(part, staff, |bar| match error.reach {
                        Reach::Near => bar == error.bar || bar == error.bar + 1,
                        Reach::Before => bar <= error.bar,
                        Reach::After => bar >= error.bar,
                    })
                });
                errors.append(&mut found);
            }
        }
        self.written = written;
        for error in errors {
            let beat = place::beat(error.onset, &self.times[error.bar]);
            self.error(
                error.code,
                error.message,
                error.bar,
                Some(error.at),
                error.line,
            )
            .beat = Some(beat);
        }
        for (spot, direction) in hung {
            let measure = &mut self.score.parts[spot.part].staves[spot.staff].measures[spot.bar];
            measure.voices[spot.voice].events[spot.event]
                .directions_mut()
                .push(direction);
        }
    }

    /// The syllables of each verse, one for each note that is struck.
    fn lyrics(&mut self) {
        let mut verses: Vec<(At, u8)> = self
            .drafts
            .bars
            .iter()
            .flat_map(|bar| &bar.lyrics)
            .map(|line| (line.at, line.verse))
            .collect();
        let mut seen = HashSet::new();
        verses.retain(|verse| seen.insert(*verse));

        for (at, verse) in verses {
            // Whether the last syllable had a hyphen, and the syllable that is
            // held: its bar, voice and event.
            let mut hyphen = false;
            let mut held: Option<(usize, usize, usize)> = None;
            for bar in 0..self.drafts.bars.len() {
                let line = self.drafts.bars[bar]
                    .lyrics
                    .iter()
                    .find(|line| line.at == at && line.verse == verse)
                    .map(|line| (line.syllables, line.line));
                let measure = &self.score.parts[at.part].staves[at.staff].measures[bar];
                let voice = measure
                    .voices
                    .iter()
                    .position(|voice| voice.number == at.voice);
                // The events of the voice, and whether each is a note that
                // takes a syllable.
                let events: Vec<bool> = voice.map_or_else(Vec::new, |voice| {
                    measure.voices[voice]
                        .events
                        .iter()
                        .enumerate()
                        .map(|(event, held)| {
                            let Event::Chord(chord) = held else {
                                return false;
                            };
                            !(0..chord.notes.len()).all(|note| {
                                self.reached.contains(&Spot {
                                    part: at.part,
                                    staff: at.staff,
                                    bar,
                                    voice,
                                    event,
                                    grace: None,
                                    note: Some(note),
                                })
                            })
                        })
                        .collect()
                });
                let struck = events.iter().filter(|struck| **struck).count();
                let Some((syllables, number)) = line else {
                    if struck > 0 {
                        held = None;
                    }
                    continue;
                };
                if !syllables.is_empty() && syllables.len() != struck {
                    if !self.unsure(at.part, at.staff, |broken| broken == bar) {
                        let count = |count: usize, one: &str| match count {
                            1 => format!("1 {one}"),
                            _ => format!("{count} {one}s"),
                        };
                        let message = format!(
                            "{} for {}: _ holds the syllable before, * is none; rests and notes \
                             a tie leads to take none",
                            count(syllables.len(), "syllable"),
                            count(struck, "note")
                        );
                        self.error("lyrics-count", message, bar, Some(at), Some(number));
                    }
                    held = None;
                    continue;
                }
                let Some(voice) = voice else { continue };
                let mut syllables = syllables.iter();
                for (event, &struck) in events.iter().enumerate() {
                    let is_rest = matches!(
                        self.score.parts[at.part].staves[at.staff].measures[bar].voices[voice]
                            .events[event],
                        Event::Rest(_)
                    );
                    if is_rest {
                        held = None;
                    }
                    if !struck {
                        continue;
                    }
                    match syllables.next() {
                        Some(Syllable::Text { text, hyphen: goes }) => {
                            let syllabic = match (hyphen, *goes) {
                                (false, false) => Syllabic::Single,
                                (false, true) => Syllabic::Begin,
                                (true, true) => Syllabic::Middle,
                                (true, false) => Syllabic::End,
                            };
                            hyphen = *goes;
                            held = Some((bar, voice, event));
                            let measure =
                                &mut self.score.parts[at.part].staves[at.staff].measures[bar];
                            if let Event::Chord(chord) = &mut measure.voices[voice].events[event] {
                                chord.lyrics.push(Lyric {
                                    number: verse,
                                    text: text.clone(),
                                    syllabic,
                                    extend: false,
                                    align: LyricAlign::default(),
                                });
                                chord.lyrics.sort_by_key(|lyric| lyric.number);
                            }
                        }
                        Some(Syllable::Held) => match held {
                            Some((bar, voice, event)) => {
                                let measure =
                                    &mut self.score.parts[at.part].staves[at.staff].measures[bar];
                                if let Event::Chord(chord) =
                                    &mut measure.voices[voice].events[event]
                                    && let Some(lyric) =
                                        chord.lyrics.iter_mut().find(|lyric| lyric.number == verse)
                                {
                                    lyric.extend = true;
                                }
                            }
                            None if !self.unsure(at.part, at.staff, |broken| broken <= bar) => {
                                self.error(
                                    "lyrics-held",
                                    "_ holds the syllable before, and there is none; * is no syllable",
                                    bar,
                                    Some(at),
                                    Some(number),
                                );
                            }
                            None => {}
                        },
                        Some(Syllable::Nothing) | None => held = None,
                    }
                }
            }
        }
    }

    /// Ids, curves, signs, barlines and the rest of the header.
    fn finish(self) -> Score {
        let mut score = self.score;
        score.info = self.drafts.info.clone();
        score.groups.clone_from(&self.drafts.groups);

        let count = self.drafts.bars.len();
        let marks: Vec<Ends> = self.drafts.bars.iter().map(Ends::of).collect();
        for staff in score.parts.iter_mut().flat_map(|part| &mut part.staves) {
            for (index, measure) in staff.measures.iter_mut().enumerate() {
                let bar = &marks[index];
                measure.left_barline = bar.opens.then_some(Barline::RepeatStart);
                measure.right_barline = match bar.barline {
                    _ if bar.closes => Barline::RepeatEnd,
                    Some(barline) => barline,
                    None if index + 1 == count => Barline::Final,
                    None => Barline::Regular,
                };
                measure.repeat_times = bar.times;
                measure.system_break = bar.system_break;
                let before = index.checked_sub(1).and_then(|before| marks[before].ending);
                let after = marks.get(index + 1).and_then(|after| after.ending);
                if let Some(numbers) = bar.ending {
                    if before != Some(numbers) {
                        measure.ending_start = Some(numbers.clone());
                    }
                    if after != Some(numbers) {
                        measure.ending_stop = Some(match bar.closes {
                            true => EndingStop::Hooked,
                            false => EndingStop::Open,
                        });
                    }
                }
            }
        }

        switches(&mut score, self.drafts, &self.times, &self.concerts);
        score.assign_ids();
        let mut spanners: Vec<Vec<Spanner>> = score.parts.iter().map(|_| Vec::new()).collect();
        for curve in &self.curves {
            let id = |spot: Spot| {
                let event = &score.parts[spot.part].staves[spot.staff].measures[spot.bar].voices
                    [spot.voice]
                    .events[spot.event];
                match (event, spot.grace, spot.note) {
                    (Event::Chord(chord), Some(grace), Some(note)) => {
                        chord.graces[grace].notes[note].id
                    }
                    (Event::Chord(chord), Some(grace), None) => chord.graces[grace].id,
                    (Event::Chord(chord), None, Some(note)) => chord.notes[note].id,
                    (event, ..) => event.id(),
                }
            };
            spanners[curve.from.part].push(Spanner::new(curve.kind, id(curve.from), id(curve.to)));
        }
        for (part, spanners) in score.parts.iter_mut().zip(spanners) {
            part.spanners = spanners;
        }
        score.assign_ids();

        for at in 0..score.groups.len() {
            let group = &score.groups[at];
            if group.symbol == GroupSymbol::Bracket && over_singers(&score, group.first, group.end)
            {
                score.groups[at].barline = false;
            }
        }

        // A quarter tone has the sign of its token on it, which stays where
        // one is needed.
        score.read_signs(QuarterForm::default(), |note, needed| {
            note.accidental = needed
        });
        for (&(bar, at), line) in &self.written {
            let measure = &mut score.parts[at.part].staves[at.staff].measures[bar];
            let Some(voice) = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == at.voice)
            else {
                continue;
            };
            for (event, (around, graces, _)) in voice.events.iter_mut().zip(&line.events) {
                let Event::Chord(chord) = event else { continue };
                print_signs(&mut chord.notes, around);
                for (grace, around) in chord.graces.iter_mut().zip(graces) {
                    print_signs(&mut grace.notes, around);
                }
            }
        }
        score
    }
}

pub(crate) fn ties(
    at: At,
    elements: &[Element],
    curves: &mut Vec<Curve>,
    reached: &mut HashSet<Spot>,
    errors: &mut Vec<Error>,
    error: &impl Fn(&'static str, String, Reach, &Element) -> Error,
) {
    for (index, element) in elements.iter().enumerate() {
        let Some(around) = element.around else {
            continue;
        };
        for (note, _) in around.tied.iter().enumerate().filter(|(_, tied)| **tied) {
            let Some(&pitch) = element.pitches.get(note) else {
                continue;
            };
            let name = tone_name(pitch, around.signs.get(note));
            let mut bar = element.bar;
            let mut failed = None;
            let mut held_to = None;
            for next in &elements[index + 1..] {
                // A voice that leaves out a bar has nothing to hold into.
                if next.bar > bar + 1 {
                    break;
                }
                bar = next.bar;
                if let Some(to) = next.pitches.iter().position(|&held| held == pitch) {
                    held_to = Some(next.spot(at.part, at.staff, Some(to)));
                    break;
                }
                if next.grace.is_some() {
                    continue;
                }
                if next.pitches.is_empty() {
                    failed = Some(("tie-open", format!("{name}~ is followed by a rest")));
                    break;
                }
                // Notes held one by one into a chord stand between a tie
                // and its end; any other note ends the search.
                if !next
                    .around
                    .is_some_and(|around| around.tied.contains(&true))
                {
                    let signs = next.around.map_or(&[][..], |around| &around.signs);
                    let names: Vec<String> = next
                        .pitches
                        .iter()
                        .enumerate()
                        .map(|(at, &tone)| tone_name(tone, signs.get(at)))
                        .collect();
                    failed = Some((
                        "tie-pitch",
                        format!(
                            "{name}~ is followed by {}; a tie holds one pitch: write {name} \
                             next, or ( ) for a slur",
                            names.join(" ")
                        ),
                    ));
                    break;
                }
            }
            match held_to {
                Some(to) => {
                    reached.insert(to);
                    curves.push(Curve {
                        kind: SpannerKind::Tie,
                        from: element.spot(at.part, at.staff, Some(note)),
                        to,
                    });
                }
                None => {
                    let (code, message) = failed.unwrap_or_else(|| {
                        ("tie-open", format!("{name}~ has no note after it to hold"))
                    });
                    errors.push(error(code, message, Reach::Near, element));
                }
            }
        }
    }
}

pub(crate) fn slurs(
    at: At,
    elements: &[Element],
    curves: &mut Vec<Curve>,
    errors: &mut Vec<Error>,
    error: &impl Fn(&'static str, String, Reach, &Element) -> Error,
) {
    let mut open: Vec<&Element> = Vec::new();
    for element in elements {
        let Some(around) = element.around else {
            continue;
        };
        for _ in 0..around.slur_ends {
            match open.pop() {
                Some(from) if std::ptr::eq(from, element) => errors.push(error(
                    "slur-open",
                    "a slur starts and ends on one note".to_string(),
                    Reach::Near,
                    element,
                )),
                // A slur is held by chords. The one from a grace note to
                // the note it leads to is drawn without being held.
                Some(from) if from.grace.is_some() || element.grace.is_some() => {
                    let own = (from.bar, from.voice, from.event)
                        == (element.bar, element.voice, element.event);
                    if !own {
                        errors.push(error(
                            "bad-mark",
                            "a slur starts and ends on a full note: put ( or ) on the note \
                             after the grace braces"
                                .to_string(),
                            Reach::Near,
                            element,
                        ));
                    }
                }
                Some(from) => curves.push(Curve {
                    kind: SpannerKind::Slur,
                    from: from.spot(at.part, at.staff, None),
                    to: element.spot(at.part, at.staff, None),
                }),
                None => errors.push(error(
                    "slur-open",
                    ") closes no slur; put ( after the first note of the phrase".to_string(),
                    Reach::Before,
                    element,
                )),
            }
        }
        open.extend(std::iter::repeat_n(element, around.slur_starts));
    }
    errors.extend(open.into_iter().map(|element| {
        error(
            "slur-open",
            "a slur is never closed; put ) after its last note".to_string(),
            Reach::After,
            element,
        )
    }));
}

/// Octave lines, hairpins and pedals, which pair over the voices of their
/// staff in the order of time.
pub(crate) fn lines(
    part: usize,
    staff: usize,
    voices: &BTreeMap<u8, Vec<Element>>,
    errors: &mut Vec<Error>,
) -> Lines {
    let mut paired = Lines::default();
    struct Open<'e, 'w> {
        line: LineKind,
        start: &'e Element<'w>,
        voice: u8,
        number: u8,
        changed: bool,
    }
    let mut marked: Vec<(u8, &Element)> = voices
        .iter()
        .flat_map(|(&voice, elements)| {
            elements
                .iter()
                .filter(|element| !element.lines.is_empty())
                .map(move |element| (voice, element))
        })
        .collect();
    // At one moment, what ends a line goes before what starts one.
    marked.sort_by_key(|&(voice, element)| {
        let starts = !matches!(element.lines.first(), Some(Mark::End { .. }));
        (element.bar, element.onset, starts, voice)
    });
    let error = |code, message: String, voice, reach, element: &Element| Error {
        code,
        message,
        at: At { part, staff, voice },
        bar: element.bar,
        onset: element.onset,
        line: element.line,
        reach,
    };
    let name = |line: LineKind| line.name().unwrap_or("8va");

    let mut open: Vec<Open> = Vec::new();
    // The numbers of the hairpins paired so far, and where each stops: one
    // that takes in its last note runs on past the mark that ends it.
    let mut running: Vec<(u8, (usize, Beats))> = Vec::new();
    for &(voice, element) in &marked {
        for mark in element.lines {
            match *mark {
                Mark::Start(line) => {
                    let number = (1..=u8::MAX)
                        .find(|&number| {
                            !running.iter().any(|&(held, ends)| {
                                held == number && (element.bar, element.onset) < ends
                            }) && !open.iter().any(|held| {
                                held.number == number
                                    && matches!(held.line, LineKind::Cresc | LineKind::Dim)
                            })
                        })
                        .unwrap_or(1);
                    open.push(Open {
                        line,
                        start: element,
                        voice,
                        number,
                        changed: false,
                    });
                }
                Mark::PedalChange => {
                    match open.iter_mut().rfind(|held| held.line == LineKind::Pedal) {
                        Some(held) => {
                            held.changed = true;
                            paired.changes.push((
                                element.spot(part, staff, None),
                                (element.bar, element.onset),
                                paired.joined.len(),
                            ));
                        }
                        None => errors.push(error(
                            "line-open",
                            "!ped-change with no pedal down; start it with !ped".to_string(),
                            voice,
                            Reach::Before,
                            element,
                        )),
                    }
                }
                Mark::End { line, after } => {
                    // There is one pedal, so the one lifted is the one that was
                    // down before this moment, whichever voice writes next.
                    let down = (line == LineKind::Pedal)
                        .then(|| {
                            open.iter().position(|held| {
                                held.line == line
                                    && (held.start.bar, held.start.onset)
                                        < (element.bar, element.onset)
                            })
                        })
                        .flatten();
                    let Some(at) = down.or_else(|| open.iter().rposition(|held| held.line == line))
                    else {
                        errors.push(error(
                            "line-open",
                            format!("!{0}-end has no !{0} before it", name(line)),
                            voice,
                            Reach::Before,
                            element,
                        ));
                        continue;
                    };
                    let held = open.remove(at);
                    let mut joined = Joined {
                        line,
                        from: held.start.spot(part, staff, None),
                        to: element.spot(part, staff, None),
                        starts: (held.start.bar, held.start.onset),
                        ends: (element.bar, element.onset),
                        offset: Beats::default(),
                        number: held.number,
                        changed: held.changed,
                    };
                    if let LineKind::Octave(_) = line {
                        if held.start.pitches.is_empty() || element.pitches.is_empty() {
                            errors.push(error(
                                "bad-mark",
                                format!("!{} starts and ends on notes, not rests", name(line)),
                                voice,
                                Reach::Near,
                                element,
                            ));
                            continue;
                        }
                        paired.joined.push(joined);
                        continue;
                    }
                    // Ended on its first note, or said to take in the note,
                    // the line runs to where the note ends.
                    if after || joined.from == joined.to {
                        joined.offset = element.length;
                        joined.ends.1 += element.length;
                    }
                    if joined.ends <= joined.starts {
                        errors.push(error(
                            "line-open",
                            format!("!{} ends where it starts", name(line)),
                            voice,
                            Reach::Near,
                            element,
                        ));
                        continue;
                    }
                    if matches!(line, LineKind::Cresc | LineKind::Dim) {
                        running.push((joined.number, joined.ends));
                    }
                    paired.joined.push(joined);
                }
                _ => {}
            }
        }
    }
    // A pedal cannot be put down while it is down, whichever voice says so.
    let mut pedals: Vec<&Joined> = paired
        .joined
        .iter()
        .filter(|joined| joined.line == LineKind::Pedal)
        .collect();
    pedals.sort_by_key(|joined| (joined.starts, joined.ends));
    let mut down: Option<&Joined> = None;
    for &joined in &pedals {
        if let Some(held) = down.filter(|held| joined.starts < held.ends) {
            // Said on both lines where they are of two voices, since only one
            // of them may be a line that an edit sends.
            let voice = |joined: &Joined| {
                marked
                    .iter()
                    .find(|(_, element)| element.spot(part, staff, None) == joined.from)
                    .copied()
            };
            let both = [voice(joined), voice(held)];
            let same = both[0].map(|held| held.0) == both[1].map(|held| held.0);
            for (number, element) in both.into_iter().flatten().take(if same { 1 } else { 2 }) {
                errors.push(error(
                    "line-open",
                    "!ped while the pedal is down: a staff has one pedal at a time, so end the \
                     one with !ped-end before the next, or write !ped-change"
                        .to_string(),
                    number,
                    Reach::Near,
                    element,
                ));
            }
        }
        if down.is_none_or(|held| joined.ends > held.ends) {
            down = Some(joined);
        }
    }
    errors.extend(open.into_iter().map(|held| {
        let message = format!(
            "!{0} never ends; put !{0}-end on its last note",
            name(held.line)
        );
        error("line-open", message, held.voice, Reach::After, held.start)
    }));
    paired
}

/// The directions at the two ends of a hairpin or pedal.
pub(crate) fn line_ends(joined: &Joined) -> (Direction, Direction) {
    let number = joined.number;
    let (start, stop) = match joined.line {
        LineKind::Pedal => (
            DirectionKind::PedalDown {
                line: joined.changed,
            },
            DirectionKind::PedalUp,
        ),
        line => (
            DirectionKind::HairpinStart {
                number,
                shape: match line {
                    LineKind::Cresc => Hairpin::Crescendo,
                    _ => Hairpin::Diminuendo,
                },
            },
            DirectionKind::HairpinStop { number },
        ),
    };
    let stop = Direction {
        offset: joined.offset,
        ..direction(stop)
    };
    (direction(start), stop)
}

/// An error of something that reaches from one event to others.
pub(crate) struct Error {
    pub code: &'static str,
    pub message: String,
    pub at: At,
    pub bar: usize,
    pub onset: Beats,
    pub line: Option<usize>,
    pub reach: Reach,
}

/// Which bars what is missing may stand in.
#[derive(Clone, Copy)]
pub(crate) enum Reach {
    /// The bar itself and the next.
    Near,
    Before,
    After,
}

/// Prints the signs asked for with `?` and `=`.
fn print_signs(notes: &mut [Note], around: &Around) {
    for (note, &(sign, named)) in notes.iter_mut().zip(&around.signs) {
        if sign == SignMark::Needed {
            continue;
        }
        note.accidental = named.or_else(|| {
            note.pitch().and_then(|pitch| {
                Accidental::of_quarters(pitch.alter_quarters, QuarterForm::default())
            })
        });
        note.accidental_parentheses = sign == SignMark::Bracketed;
    }
}

/// The direction a bar item puts over the top staff, and its place among those
/// at one moment. `at_end` is whether it stands at the end of its bar.
pub(crate) fn score_mark(value: &ItemValue, at_end: bool) -> Option<(u8, Direction)> {
    Some(match value {
        ItemValue::Tempo(Some(text)) => (0, direction(words(text, false, true))),
        ItemValue::Metronome(Some(mark)) => (
            1,
            direction(DirectionKind::Metronome {
                beat: mark.beat,
                dots: mark.dots,
                per_minute: mark.per_minute.clone(),
                parentheses: false,
            }),
        ),
        ItemValue::TempoChange(Some(text)) => (
            2,
            Direction {
                placement: Some(Placement::Above),
                ..direction(words(text, true, false))
            },
        ),
        ItemValue::Rehearsal(Some(text)) => (
            3,
            direction(DirectionKind::Rehearsal {
                text: text.clone(),
                enclosure: Enclosure::Rectangle,
            }),
        ),
        ItemValue::Sign(Some(sign)) => (
            4,
            match sign.words() {
                None if *sign == form::Sign::Segno => direction(DirectionKind::Segno),
                None => direction(DirectionKind::Coda),
                // Words that end the bar stand against its barline.
                Some(said) => Direction {
                    align: at_end.then_some(DirectionAlign::Right),
                    ..direction(words(said, false, true))
                },
            },
        ),
        _ => return None,
    })
}

/// Why the first bar takes no break.
pub(crate) const FIRST_BAR_BREAK: &str =
    "a system always starts on the first bar, so it takes no break=";

/// What a bar line says of the ends of its bar, and of the break before it.
struct Ends<'a> {
    opens: bool,
    closes: bool,
    barline: Option<Barline>,
    times: Option<u8>,
    ending: Option<&'a Vec<u8>>,
    system_break: Option<Break>,
}

impl<'a> Ends<'a> {
    fn of(bar: &BarDraft<'a>) -> Self {
        let mut ends = Self {
            opens: false,
            closes: false,
            barline: None,
            times: None,
            ending: None,
            system_break: None,
        };
        for &(item, _) in &bar.items {
            match &item.value {
                ItemValue::Repeat(Some(repeat)) => {
                    ends.opens |= *repeat != Repeat::End;
                    ends.closes |= *repeat != Repeat::Start;
                }
                ItemValue::Barline(barline) => ends.barline = *barline,
                ItemValue::Times(times) => ends.times = *times,
                ItemValue::Ending(numbers) => ends.ending = numbers.as_ref(),
                ItemValue::Break(held) => ends.system_break = *held,
                _ => {}
            }
        }
        ends
    }
}

/// Puts in the changes of instrument, with the key each bar of their parts then
/// writes and the clef of each new instrument. The notes are written for them as
/// they stand. `concerts` is the concert key in force in each bar.
fn switches(score: &mut Score, drafts: &Drafts, times: &[TimeSignature], concerts: &[i8]) {
    for at in 0..score.parts.len() {
        if !drafts
            .bars
            .iter()
            .any(|bar| bar.switches.iter().any(|held| held.0 == at))
        {
            continue;
        }
        // Stored as a change made in an editor stores it, which a way back
        // names, and a change that names no instrument differs from.
        let unstored = score.parts[at].instrument;
        let told = played(score, at);
        score.parts[at].instrument = unstored.or(told);
        // The bars that state a change, each with its instrument where named.
        let mut stated: Vec<(usize, Option<Instrument>)> = Vec::new();
        for (bar, draft) in drafts.bars.iter().enumerate().skip(1) {
            let Some(&(_, spec)) = draft.switches.iter().find(|held| held.0 == at) else {
                continue;
            };
            let before = state_at(&score.parts[at], bar - 1);
            let heard = playing(score, at, bar - 1);
            let new = switch_said(score, at, &before, heard, spec);
            let part = &score.parts[at];
            // What says what is in force already is never stored.
            if (new.instrument, new.transpose) == (before.instrument, before.transpose)
                && same_short(part, &new, &before)
            {
                continue;
            }
            stated.push((bar, new.instrument));
            for staff in &mut score.parts[at].staves {
                staff.measures[bar].attributes.switch = Some(new.clone());
            }
        }
        let part = &mut score.parts[at];
        if stated.is_empty() {
            part.instrument = unstored;
            continue;
        }

        let transposes = part.transposes();
        for (index, staff) in part.staves.iter_mut().enumerate() {
            let draft = drafts.parts[at].clefs[index];
            let mut running = draft;
            // What a staff goes back to after drums, where the instrument has
            // no clef for it.
            let mut pitched = match draft.is_percussion() {
                false => draft,
                true if index == 0 => Clef::TREBLE,
                true => Clef::BASS,
            };
            let mut written = None;
            let mut after_drums = false;
            for (bar, measure) in staff.measures.iter_mut().enumerate() {
                let instrument = stated.iter().find(|held| held.0 == bar);
                let instrument = instrument.and_then(|held| held.1);
                // A clef that opens a line of the bar stays.
                if measure.attributes.clef.is_none()
                    && let Some(instrument) = instrument
                {
                    let own = instrument.row().clefs.get(index).copied();
                    // Drums take every staff of the part.
                    let own = own.or_else(|| instrument.is_drums().then_some(Clef::PERCUSSION));
                    let own = own.or_else(|| running.is_percussion().then_some(pitched));
                    if let Some(clef) = own
                        && clef != running
                    {
                        measure.attributes.clef = Some(clef);
                    }
                }
                running = measure.attributes.clef.unwrap_or(running);
                let drum = running.is_percussion();
                let changes = measure.clef_changes(&times[bar]);
                running = changes.last().map_or(running, |&(_, clef)| clef);
                running = measure.closing_clef.unwrap_or(running);

                if drum {
                    // A staff of drums throughout states no key. A run of drums
                    // further on states an open one that is not printed.
                    let head = bar > 0 && !after_drums;
                    measure.attributes.key = head.then_some(Key::C_MAJOR);
                    measure.attributes.key_hidden = head;
                    written = Some(Key::C_MAJOR);
                    after_drums = true;
                    continue;
                }
                pitched = running;
                let concert = Key::Fifths(concerts[bar]);
                let key = transposes[bar].map_or(concert.clone(), |by| by.written_key(&concert));
                // The first pitched bar after drums states its key, even the
                // open one, as a change of instrument does.
                let changed = after_drums || bar == 0 || concerts[bar] != concerts[bar - 1];
                measure.attributes.key =
                    (changed || written.as_ref() != Some(&key)).then(|| key.clone());
                written = Some(key);
                after_drums = false;
            }
        }
    }
}

/// Whether a line is one rest for the whole bar.
fn whole_rest(tokens: &[Token]) -> bool {
    matches!(
        tokens,
        [Token::Event(form::Event {
            length: Some(Length::Bar),
            ..
        })]
    )
}

fn tone_name((pitch, drum): Tone, sign: Option<&(SignMark, Option<Accidental>)>) -> String {
    match drum {
        Some(key) => drums::name(key).unwrap_or("a drum").to_string(),
        None => signed_name(pitch, sign.and_then(|&(_, named)| named)),
    }
}

/// What to say of a voice that does not last as long as its bar. `longest` is
/// whether no other voice of its staff lasts longer.
pub(crate) fn length_finding(
    length: Beats,
    expected: Beats,
    time: &TimeSignature,
    short: bool,
    longest: bool,
    first_bar: bool,
) -> Option<Finding> {
    let metre = time.measure_length();
    let written = |needed| {
        format!(
            "{} written, {} needed",
            beats(length, time),
            mixed(needed, time)
        )
    };
    let (code, beat, message) = if length > expected {
        // Only a whole-bar rest beside a short bar's notes is over the bar and
        // not over the metre, and it says nothing of the length.
        if length <= metre {
            return None;
        }
        let over = beats(length - metre, time);
        (
            "bar-long",
            place::beat(metre, time),
            format!("{}; {over} too many", written(metre)),
        )
    } else {
        let missing = expected - length;
        let verb = match one_beat(missing, time) {
            true => "is",
            false => "are",
        };
        let beat = place::beat(length, time);
        let mut message = format!(
            "{}; {} {verb} missing from beat {beat}",
            written(expected),
            beats(missing, time)
        );
        if short {
            message.push_str(" (the other voices of this short bar are longer)");
        }
        match longest {
            true => {
                if first_bar && !short {
                    message.push_str("; a pickup is written bar 0 short");
                }
                ("bar-short", beat, message)
            }
            false => {
                message.push_str("; fill the voice with s");
                ("voice-short", beat, message)
            }
        }
    };
    let mut finding = Finding::error(code, message);
    finding.beat = Some(beat);
    Some(finding)
}
