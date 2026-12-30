//! Lines over a run of notes, what an octave line does to the pitches under
//! it, what keeps a line over its notes, and the moving of a line's ends.

use crate::hairpins::{Rewritten, Wedge, rewritten_staff, wedges};
use crate::marks::{self, Sounding, host};
use crate::{BarAt, BarRange, Caret, CaretLine, Entry, Session};
use otofu_drawlist::{PathCommand, Point, Rect};
use otofu_engrave::hit::{self, Target};
use otofu_engrave::layout::{Attached, Mark, MarkKind, MarkRole, Source};
use otofu_engrave::metrics::Metrics;
use otofu_engrave::place::Spot;
use otofu_engrave::staffpos::STAFF_LINES;
use otofu_model::{
    Beats, Chord, Command, Direction, DirectionKind, Event, EventAt, GlissandoLine, Id, Located,
    Note, NotePlacement, Ornament, OrnamentKind, Part, Pitch, Placement, Score, Spanner,
    SpannerKind, Staff, TimeSignature,
};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::mem::discriminant;

/// A line [`Session::line_toggle`] draws over what is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    /// 8va.
    OctaveUp,
    /// 8vb.
    OctaveDown,
    /// 15ma.
    TwoOctavesUp,
    /// 15mb.
    TwoOctavesDown,
    /// A trill with a wavy line.
    Trill,
    /// Pedal signs.
    Pedal,
    PedalLine,
    /// A straight line from note to note.
    Glissando,
    GlissandoWavy,
    DashedSlur,
    /// A solid line beside the staff, over the notes.
    Line,
    DashedLine,
    /// A line with hooks at its ends.
    Bracket,
    DashedBracket,
}

/// An end of a line: the earlier or the later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GripEnd {
    From,
    To,
}

/// An end of a line taken hold of.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LineGrip {
    /// Names the line's ink, as a click on it does.
    pub line: Source,
    pub end: GripEnd,
    /// Where on the page it was taken.
    pub at: Point,
}

/// How far from where it was taken an end is left where it is, in staff spaces.
/// Its ink can stand nearer to another stop than to its own: a trill line is
/// drawn up to the next note.
const GRIP_SLIP: f32 = 1.0;

/// Where an end can be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LineStop {
    /// A measure of the staff of the end.
    pub measure: Id,
    pub onset: Beats,
    /// Where to show it, as a caret is shown.
    pub drawn: CaretLine,
}

/// What dropping an end does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineMove {
    pub commands: Vec<Command>,
    /// Names the line's ink once the commands are applied.
    pub line: Source,
}

/// An end of a gripped line, as the score has it.
#[derive(Debug, Clone, Copy)]
struct Tip {
    staff: usize,
    voice: u8,
    /// The bar, and the moment in it with a direction's offset counted.
    moment: Moment,
}

/// A line with two ends that can be moved. Its spanners have their ends in the
/// order of time.
enum Shape<'a> {
    Slur(Spanner),
    Octave(Spanner),
    Trill(Spanner),
    Hairpin(Wedge),
    Pedal(Vec<PedalMark<'a>>),
}

struct Gripped<'a> {
    part: usize,
    /// The earlier end, then the later.
    tips: [Tip; 2],
    /// What its ink is named by, the name a click gives first.
    names: Vec<Source>,
    shape: Shape<'a>,
}

impl Gripped<'_> {
    /// Hairpins, slurs and pedals keep a length; the other lines cover their
    /// end chords, and may shrink to one.
    fn keeps_length(&self) -> bool {
        !matches!(self.shape, Shape::Octave(_) | Shape::Trill(_))
    }
}

/// How far the lines of its kind before and after let a line's ends go.
#[derive(Default)]
struct Limits {
    /// Where the one before ends.
    lo: Option<Moment>,
    /// Where the one after starts.
    hi: Option<Moment>,
}

/// The kinds that can be turned into one another.
enum Family {
    /// [`SpannerKind::OctaveLine`]'s count.
    Octave(i8),
    Trill,
    /// Drawn as a line rather than as signs.
    Pedal {
        line: bool,
    },
    Glissando(GlissandoLine),
    DashedSlur,
    /// Dashes and line brackets, which are directions.
    Direction,
}

impl LineKind {
    /// What the page menu offers, which is all it can tick.
    const OFFERED: [Self; 14] = [
        Self::OctaveUp,
        Self::OctaveDown,
        Self::TwoOctavesUp,
        Self::TwoOctavesDown,
        Self::Trill,
        Self::Pedal,
        Self::PedalLine,
        Self::Glissando,
        Self::GlissandoWavy,
        Self::DashedSlur,
        Self::Line,
        Self::DashedLine,
        Self::Bracket,
        Self::DashedBracket,
    ];

    fn family(self) -> Family {
        match self {
            Self::OctaveUp => Family::Octave(1),
            Self::OctaveDown => Family::Octave(-1),
            Self::TwoOctavesUp => Family::Octave(2),
            Self::TwoOctavesDown => Family::Octave(-2),
            Self::Trill => Family::Trill,
            Self::Pedal => Family::Pedal { line: false },
            Self::PedalLine => Family::Pedal { line: true },
            Self::Glissando => Family::Glissando(GlissandoLine::Straight),
            Self::GlissandoWavy => Family::Glissando(GlissandoLine::Wavy),
            Self::DashedSlur => Family::DashedSlur,
            Self::Line | Self::DashedLine | Self::Bracket | Self::DashedBracket => {
                Family::Direction
            }
        }
    }
}

/// A bar, and a moment in it.
type Moment = (usize, Beats);

/// A chord of a staff, and when it starts.
struct Timed<'a> {
    moment: Moment,
    voice: u8,
    chord: &'a Chord,
}

/// The chords of a staff, in score order.
fn timed(staff: &Staff) -> Vec<Timed<'_>> {
    let mut chords = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                if let Event::Chord(chord) = event {
                    chords.push(Timed {
                        moment: (bar, onset),
                        voice: voice.number,
                        chord,
                    });
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    chords
}

fn moments(chords: &[Timed]) -> HashMap<Id, Moment> {
    chords
        .iter()
        .map(|timed| (timed.chord.id, timed.moment))
        .collect()
}

/// The notes of a chord and of its graces.
fn sounded(chord: &Chord) -> impl Iterator<Item = &Note> {
    let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
    graces.chain(&chord.notes)
}

/// When each note of these chords and of their graces sounds.
fn note_moments(chords: &[Timed]) -> HashMap<Id, Moment> {
    chords
        .iter()
        .flat_map(|timed| sounded(timed.chord).map(|note| (note.id, timed.moment)))
        .collect()
}

/// The pitch or position of each of them.
fn note_placements(chords: &[Timed]) -> HashMap<Id, NotePlacement> {
    chords
        .iter()
        .flat_map(|timed| sounded(timed.chord))
        .map(|note| (note.id, note.placement))
        .collect()
}

pub(super) fn has_octave_lines(part: &Part) -> bool {
    part.spanners
        .iter()
        .any(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }))
}

/// `placement` moved by `by` octaves. A drum has none to move.
pub(super) fn octaves_on(placement: NotePlacement, by: i8) -> NotePlacement {
    match placement {
        NotePlacement::Pitched(pitch) => NotePlacement::Pitched(Pitch {
            // Saturating, since a copy's text can say anything.
            octave: pitch.octave.saturating_add(by),
            ..pitch
        }),
        unpitched => unpitched,
    }
}

/// `from` and `to` moved out until no tie joins a note under an octave line
/// between them to one outside it, in any voice, since the two would differ in
/// pitch.
fn over_ties(
    spanners: &[Spanner],
    notes: &HashMap<Id, Moment>,
    (mut from, mut to): (Moment, Moment),
) -> (Moment, Moment) {
    loop {
        let before = (from, to);
        for tie in spanners {
            if tie.kind != SpannerKind::Tie {
                continue;
            }
            let (Some(&one), Some(&other)) = (notes.get(&tie.from), notes.get(&tie.to)) else {
                continue;
            };
            if (from..=to).contains(&one) != (from..=to).contains(&other) {
                from = from.min(one).min(other);
                to = to.max(one).max(other);
            }
        }
        if before == (from, to) {
            return before;
        }
    }
}

/// Where each event of a staff starts, and with `ends` where each bar ends.
fn onsets(staff: &Staff, ends: bool) -> BTreeSet<Moment> {
    let mut moments = BTreeSet::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        let mut longest = Beats::default();
        let mut empty = true;
        for voice in &measure.voices {
            empty &= voice.events.is_empty();
            let mut onset = Beats::default();
            for event in &voice.events {
                moments.insert((bar, onset));
                onset += event.whole_notes(&time);
            }
            longest = longest.max(onset);
        }
        // A mark needs an event to hang on.
        if ends && !empty {
            // A free bar is as long as its longest voice.
            let length = match time {
                TimeSignature::Free => longest,
                _ => time.measure_length(),
            };
            moments.insert((bar, length));
        }
    }
    moments
}

fn widened(rect: Rect, slack: f32) -> Rect {
    Rect::new(
        rect.left - slack,
        rect.top - slack,
        rect.right + slack,
        rect.bottom + slack,
    )
}

/// The chords a line from `from` to `to` ends on: both in one voice where a
/// voice has a chord at each, since MusicXML looks for the end in the voice of
/// the start, and among those the ones `rank` puts first.
fn end_chords<R: Ord>(
    chords: &[Timed],
    from: Moment,
    to: Moment,
    rank: impl Fn(&Timed) -> R,
) -> Option<(Id, Id)> {
    let at = |moment: Moment| chords.iter().filter(move |timed| timed.moment == moment);
    let first = at(from).min_by_key(|start| {
        let alone = !at(to).any(|end| end.voice == start.voice);
        (alone, rank(start))
    })?;
    let last = at(to).min_by_key(|end| (end.voice != first.voice, rank(end)))?;
    Some((first.chord.id, last.chord.id))
}

/// `line` over what a batch has left of the notes it covered in `before`: the
/// chords it covered that still stand, and those the batch put in between its
/// two old moments, save under a line the batch brings. `None` where neither is
/// left, where only chords of replaced bars would be (`whole_bars`), where a
/// slur is left with one moment, which is no curve, and where both its ends
/// stand, since it was then taken off on purpose. A slur between two staves has
/// no staff that holds both its ends, and is not followed.
fn followed(before: &Part, after: &Part, line: Spanner, whole_bars: bool) -> Option<Spanner> {
    before
        .staves
        .iter()
        .zip(&after.staves)
        .find_map(|(was, is)| {
            let had = timed(was);
            let was = moments(&had);
            let (&from, &to) = (was.get(&line.from)?, was.get(&line.to)?);
            let mut chords = timed(is);
            let stands = |id: Id| chords.iter().any(|timed| timed.chord.id == id);
            if stands(line.from) && stands(line.to) {
                return None;
            }

            // A slur or a trill line runs over the chords of its own voice only.
            let voices: Vec<u8> = had
                .iter()
                .filter(|timed| [line.from, line.to].contains(&timed.chord.id))
                .map(|timed| timed.voice)
                .collect();
            let span = from.min(to)..=from.max(to);
            // The stretches of the lines of its kind that the batch brings.
            let now = moments(&chords);
            let brought: Vec<(Moment, Moment)> = after
                .spanners
                .iter()
                .filter(|new| {
                    discriminant(&new.kind) == discriminant(&line.kind)
                        && !before.spanners.iter().any(|held| held.id == new.id)
                })
                .filter_map(|new| {
                    let (&one, &other) = (now.get(&new.from)?, now.get(&new.to)?);
                    Some((one.min(other), one.max(other)))
                })
                .collect();
            // A chord that was there goes by where it was, so that one which only
            // slid up into the span is not taken in.
            chords.retain(|timed| {
                (matches!(line.kind, SpannerKind::OctaveLine { .. })
                    || voices.contains(&timed.voice))
                    && match was.get(&timed.chord.id) {
                        Some(old) => span.contains(old),
                        None => {
                            span.contains(&timed.moment)
                                && !brought
                                    .iter()
                                    .any(|&(from, to)| (from..=to).contains(&timed.moment))
                        }
                    }
            });
            if whole_bars && !chords.iter().any(|timed| was.contains_key(&timed.chord.id)) {
                return None;
            }
            let from = chords.iter().map(|timed| timed.moment).min()?;
            let to = chords.iter().map(|timed| timed.moment).max()?;
            if line.kind == SpannerKind::Slur && from == to {
                return None;
            }
            let (first, last) = end_chords(&chords, from, to, |timed| {
                let own = [line.from, line.to].contains(&timed.chord.id);
                (!own, timed.voice)
            })?;
            Some(Spanner {
                from: first,
                to: last,
                ..line
            })
        })
}

/// A direction of a pedal where it stands on its staff.
#[derive(Debug, Clone, Copy)]
pub(super) struct PedalMark<'a> {
    pub(super) event: Id,
    pub(super) index: usize,
    voice: u8,
    below: bool,
    /// The bar, and the moment in it with the direction's own offset counted.
    moment: Moment,
    /// `moment`, with a barline named as the start of the next bar.
    at: Moment,
    kind: &'a DirectionKind,
}

/// The pedals among the marks of one side of a staff, each the places of its
/// down, changes and up, paired as the engraver does: in the order collected,
/// where a down ends the pedal still open, unless it stands at the same moment,
/// which is one pedal written twice. A down nothing releases is a pedal too.
///
/// Each mark is its place, its moment and its kind. Other kinds are passed
/// over.
pub(super) fn paired_pedals<'a, M: PartialEq>(
    marks: impl IntoIterator<Item = (usize, M, &'a DirectionKind)>,
) -> Vec<Vec<usize>> {
    let mut pedals = Vec::new();
    // With the moment it went down.
    let mut open: Option<(M, Vec<usize>)> = None;
    for (at, moment, kind) in marks {
        match kind {
            DirectionKind::PedalDown { .. } => match &mut open {
                Some((down, pedal)) if *down == moment => pedal.push(at),
                _ => pedals.extend(open.replace((moment, vec![at])).map(|(_, pedal)| pedal)),
            },
            DirectionKind::PedalChange => {
                if let Some((_, pedal)) = &mut open {
                    pedal.push(at);
                }
            }
            DirectionKind::PedalUp => {
                if let Some((_, mut pedal)) = open.take() {
                    pedal.push(at);
                    pedals.push(pedal);
                }
            }
            _ => {}
        }
    }
    pedals.extend(open.map(|(_, pedal)| pedal));
    pedals
}

/// The length of each bar of a staff, or `None` in free time.
pub(super) fn bar_lengths(staff: &Staff) -> Vec<Option<Beats>> {
    let mut time = TimeSignature::new(4, 4);
    staff
        .measures
        .iter()
        .map(|measure| {
            if let Some(stated) = &measure.attributes.time {
                time = stated.clone();
            }
            (!matches!(time, TimeSignature::Free)).then(|| time.measure_length())
        })
        .collect()
}

/// `moment`, with a barline named as the start of the next bar, so that the two
/// ways of writing it compare equal.
pub(super) fn barred((bar, onset): Moment, lengths: &[Option<Beats>]) -> Moment {
    match lengths[bar] {
        Some(length) if onset >= length => (bar + 1, Beats::default()),
        _ => (bar, onset),
    }
}

/// The side a direction is drawn on: below, above on a sung staff, unless it
/// says.
fn is_below(direction: &Direction, sung: bool) -> bool {
    direction
        .placement
        .map_or(!sung, |placement| placement == Placement::Below)
}

fn is_pedal(kind: &DirectionKind) -> bool {
    matches!(
        kind,
        DirectionKind::PedalDown { .. } | DirectionKind::PedalUp | DirectionKind::PedalChange
    )
}

/// The pedal marks of a staff, in the order the engraver collects them.
fn pedal_marks(staff: &Staff, sung: bool) -> Vec<PedalMark<'_>> {
    let lengths = bar_lengths(staff);
    let mut marks = Vec::new();
    let mut time = TimeSignature::new(4, 4);
    for (bar, measure) in staff.measures.iter().enumerate() {
        if let Some(stated) = &measure.attributes.time {
            time = stated.clone();
        }
        for voice in &measure.voices {
            let mut onset = Beats::default();
            for event in &voice.events {
                for (index, direction) in event.directions().iter().enumerate() {
                    if !is_pedal(&direction.kind) {
                        continue;
                    }
                    let moment = (bar, onset + direction.offset);
                    marks.push(PedalMark {
                        event: event.id(),
                        index,
                        voice: voice.number,
                        below: is_below(direction, sung),
                        moment,
                        at: barred(moment, &lengths),
                        kind: &direction.kind,
                    });
                }
                onset += event.whole_notes(&time);
            }
        }
    }
    marks
}

/// The pedals of a staff, those above it first.
fn staff_pedals(staff: &Staff, sung: bool) -> Vec<Vec<PedalMark<'_>>> {
    let marks = pedal_marks(staff, sung);
    [false, true]
        .into_iter()
        .flat_map(|side| {
            paired_pedals(
                marks
                    .iter()
                    .enumerate()
                    .filter(|(_, mark)| mark.below == side)
                    .map(|(at, mark)| (at, mark.moment, mark.kind)),
            )
        })
        .map(|pedal| pedal.into_iter().map(|at| marks[at]).collect())
        .collect()
}

/// Whether a pedal goes down as a line rather than as a sign.
fn drawn_as_line(pedal: &[PedalMark]) -> bool {
    matches!(pedal[0].kind, DirectionKind::PedalDown { line: true })
}

/// Puts a down or an up of a pedal in the list of an event that starts at
/// `onset`, ahead of the marks of its side that come after it. An up goes ahead
/// of a down at its own moment too, since marks pair in the order listed.
fn put_pedal(slots: &mut Vec<Option<Direction>>, onset: Beats, direction: Direction, sung: bool) {
    let up = direction.kind == DirectionKind::PedalUp;
    let moment = onset + direction.offset;
    let below = is_below(&direction, sung);
    let place = slots.iter().position(|held| {
        held.as_ref().is_some_and(|held| {
            let at = onset + held.offset;
            is_pedal(&held.kind)
                && is_below(held, sung) == below
                && (at > moment || up && at == moment && held.kind != DirectionKind::PedalUp)
        })
    });
    slots.insert(place.unwrap_or(slots.len()), Some(direction));
}

/// A pedal mark with no side stated, `offset` into its event.
fn unplaced(kind: DirectionKind, offset: Beats) -> Direction {
    Direction {
        kind,
        placement: None,
        source_height: None,
        offset,
        shift: 0,
        align: None,
    }
}

/// The voice a mark of a pedal is to hang in so that it keeps its place among
/// the others of its bar: that of the one of its side before it, else of the
/// one after. Marks in `gone` are passed over.
fn voice_among(
    marks: &[PedalMark],
    (bar, onset): Moment,
    below: bool,
    gone: &HashSet<(Id, usize)>,
) -> Option<u8> {
    let kept = marks.iter().filter(|mark| {
        mark.moment.0 == bar && mark.below == below && !gone.contains(&(mark.event, mark.index))
    });
    let before = kept.clone().filter(|mark| mark.moment.1 <= onset);
    before
        .max_by_key(|mark| mark.moment.1)
        .or_else(|| kept.min_by_key(|mark| mark.moment.1))
        .map(|mark| mark.voice)
}

/// What an octave line displaces: every chord from `from` to `to`, in any
/// voice.
#[derive(Debug, Clone, Copy)]
struct Reach {
    from: Moment,
    to: Moment,
    octaves: i8,
}

/// `spanner` as an octave line over the chords `moments` names, whichever of
/// its ends comes first.
fn reach(spanner: &Spanner, moments: &HashMap<Id, Moment>) -> Option<Reach> {
    let SpannerKind::OctaveLine { octaves } = spanner.kind else {
        return None;
    };
    let (from, to) = (*moments.get(&spanner.from)?, *moments.get(&spanner.to)?);
    Some(Reach {
        from: from.min(to),
        to: from.max(to),
        octaves,
    })
}

/// `line` cut back to the chords it covers outside `winner`: those before it
/// or those after it, and where there are both, the side with more chords, the
/// earlier where equal, since one line cannot be two. `None` where none is
/// left.
fn cut_back(
    line: Spanner,
    winner: &Spanner,
    chords: &[Timed],
    moments: &HashMap<Id, Moment>,
) -> Option<Spanner> {
    let (own, over) = (reach(&line, moments)?, reach(winner, moments)?);
    let covered = chords
        .iter()
        .map(|timed| timed.moment)
        .filter(|moment| (own.from..=own.to).contains(moment));
    let before: Vec<Moment> = covered.clone().filter(|&at| at < over.from).collect();
    let after: Vec<Moment> = covered.filter(|&at| at > over.to).collect();
    let left = if after.len() > before.len() {
        after
    } else {
        before
    };
    let (from, to) = (*left.iter().min()?, *left.iter().max()?);
    let (from, to) = end_chords(chords, from, to, |timed| {
        (![line.from, line.to].contains(&timed.chord.id), timed.voice)
    })?;
    Some(Spanner { from, to, ..line })
}

/// How many octaves each moment of a staff is displaced by its octave lines,
/// read as the engraver reads them.
pub(super) struct Displacement(Vec<Reach>);

impl Displacement {
    /// `lines` in the order their part lists them.
    fn over<'a>(
        lines: impl IntoIterator<Item = &'a Spanner>,
        moments: &HashMap<Id, Moment>,
    ) -> Self {
        Self(
            lines
                .into_iter()
                .filter_map(|line| reach(line, moments))
                .collect(),
        )
    }

    /// The octave lines of one staff of `score`.
    pub(super) fn of(score: &Score, part: usize, staff: usize) -> Self {
        let lines = score.parts.get(part).map_or(&[][..], |part| &part.spanners);
        // Spares the walk over the staff, which a pointer moving in entry mode
        // would repeat.
        let any = lines
            .iter()
            .any(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }));
        match score
            .parts
            .get(part)
            .and_then(|part| part.staves.get(staff))
        {
            Some(staff) if any => Self::over(lines, &moments(&timed(staff))),
            _ => Self(Vec::new()),
        }
    }

    /// How many octaves nearer the staff a chord at `moment` is drawn than its
    /// pitch would place it. Where lines overlap the larger magnitude wins,
    /// and of two as large the one listed first.
    pub(super) fn at(&self, moment: (usize, Beats)) -> i8 {
        self.0
            .iter()
            .filter(|reach| reach.from <= moment && moment <= reach.to)
            .fold(0, |shift, reach| {
                if reach.octaves.unsigned_abs() > shift.unsigned_abs() {
                    reach.octaves
                } else {
                    shift
                }
            })
    }
}

/// What a line command acts on: lines themselves, where they alone are held,
/// and otherwise the notes and rests.
enum Picks {
    Lines {
        /// The octave lines, trill lines and glissandi.
        ids: Vec<Id>,
        /// Ink of pedals.
        pedals: Vec<Source>,
    },
    Notes(Vec<Id>),
}

/// The trill lines [`Session::line_toggle`] acts on for one held voice, or one
/// held by itself.
struct TrillAim {
    /// Those over just the held chords, or the held one.
    there: Vec<Spanner>,
    /// The line to draw, and those of the voice it overlaps.
    line: Spanner,
    overlapped: Vec<Spanner>,
}

/// Two notes for a glissando, and the one already between them.
struct GlissandoAim {
    there: Option<Spanner>,
    from: Id,
    to: Id,
}

impl GlissandoAim {
    fn is(&self, line: GlissandoLine) -> bool {
        self.there
            .is_some_and(|there| there.kind == SpannerKind::Glissando { line })
    }
}

/// The pedals [`Session::line_toggle`] acts on in one part.
struct PedalAim<'a> {
    part: usize,
    /// The staff the pedal goes under.
    staff: usize,
    sung: bool,
    /// Where the first held chord or rest starts and the last one ends.
    from: Moment,
    to: Moment,
    /// Those of the staff on the side a new one is drawn.
    pedals: Vec<Vec<PedalMark<'a>>>,
    /// The one of them over just this stretch.
    there: Option<usize>,
}

impl PedalAim<'_> {
    /// Whether the pedal already there is a line, where there is one.
    fn line(&self) -> Option<bool> {
        self.there.map(|there| drawn_as_line(&self.pedals[there]))
    }
}

/// What [`Session::line_toggle`] does about octave lines in one staff.
struct Aim {
    part: usize,
    staff: usize,
    /// The octave lines the staff has.
    had: Vec<Spanner>,
    /// Those of `had` acted on: the held ones, or those already over just the
    /// held notes.
    there: Vec<Spanner>,
    /// The line to draw over the held notes, and those of `had` it would
    /// leave. `None` where lines themselves are held.
    over: Option<(Spanner, Vec<Spanner>)>,
}

impl Aim {
    /// Whether the staff counts as having a line of `octaves` already.
    fn has(&self, octaves: i8) -> bool {
        let of = |line: &Spanner| line.kind == SpannerKind::OctaveLine { octaves };
        match self.over {
            Some(_) => self.there.iter().any(of),
            None => self.there.iter().all(of),
        }
    }
}

impl Session {
    /// The octave lines, trill lines and glissandi of the score.
    pub(super) fn lines(&self) -> impl Iterator<Item = &Spanner> {
        self.score
            .parts
            .iter()
            .flat_map(|part| &part.spanners)
            .filter(|spanner| {
                matches!(
                    spanner.kind,
                    SpannerKind::OctaveLine { .. }
                        | SpannerKind::TrillLine
                        | SpannerKind::Glissando { .. }
                )
            })
    }

    /// The octave lines on one staff, in the order its part lists them.
    fn octave_lines(&self, part: usize, moments: &HashMap<Id, Moment>) -> Vec<Spanner> {
        self.score.parts[part]
            .spanners
            .iter()
            .filter(|line| reach(line, moments).is_some())
            .copied()
            .collect()
    }

    /// The commands that leave a staff with these octave lines, every note
    /// staying where it stands on the page: each pitch moves by the octaves
    /// its displacement changes by. Printed signs are left alone, since
    /// nothing changes on the page.
    fn with_octave_lines(&self, part: usize, staff: usize, lines: &[Spanner]) -> Vec<Command> {
        let chords = timed(&self.score.parts[part].staves[staff]);
        let moments = moments(&chords);
        let had = self.octave_lines(part, &moments);
        let added: Vec<Spanner> = lines
            .iter()
            .filter(|line| !had.contains(line))
            .copied()
            .collect();
        let mut commands: Vec<Command> = had
            .iter()
            .filter(|line| !lines.contains(line))
            .map(|line| Command::RemoveSpanner { id: line.id })
            .collect();
        commands.extend(added.iter().map(|&spanner| Command::AddSpanner { spanner }));

        let before = Displacement::over(&had, &moments);
        // In the order the batch leaves them, which settles which of two as
        // large wins.
        let after = Displacement::over(
            had.iter().filter(|line| lines.contains(line)).chain(&added),
            &moments,
        );
        for Timed { moment, chord, .. } in &chords {
            let by = after.at(*moment) - before.at(*moment);
            commands.extend(sounded(chord).filter_map(|note| {
                let placement = octaves_on(note.placement, by);
                (placement != note.placement).then_some(Command::SetPlacement {
                    note: note.id,
                    placement,
                })
            }));
        }
        commands
    }

    /// What keeps every note where it stands on the page through `commands`,
    /// which leave the score as `after`: an edit can slide notes, or an end of
    /// an octave line, so that other notes come under the line or out from
    /// under it, and their pitches follow. A note the batch gives a pitch is
    /// left alone, and so is one it puts in, with two exceptions: the later
    /// pieces of a note split at a barline go as the note did, and `carried`
    /// names pasted notes with the octaves a line displaced them by where they
    /// were copied, so that they stand as they did there.
    ///
    /// The voice the lengths mode is setting is the exception: its pitches are
    /// the ones played, so they stay and the notes move on the page instead,
    /// and only a line with an end in it goes on over one of its ties.
    ///
    /// Where that would part two tied notes, the line goes on over the tie, as
    /// one drawn there would. Where the batch brings two lines over the same
    /// notes, one stays as it is and the other is cut back to what it covers
    /// outside it, since a note is read under one line.
    pub(super) fn held_in_place(
        &self,
        after: &Score,
        commands: &[Command],
        carried: &HashMap<Id, i8>,
    ) -> Vec<Command> {
        let given: HashSet<Id> = commands
            .iter()
            .filter_map(|command| match command {
                Command::SetPlacement { note, .. } => Some(*note),
                _ => None,
            })
            .collect();
        let mut kept = Vec::new();
        for (part, (was, is)) in self.score.parts.iter().zip(&after.parts).enumerate() {
            if !has_octave_lines(was)
                && !has_octave_lines(is)
                && carried.values().all(|&by| by == 0)
            {
                continue;
            }
            for (staff, (was_staff, is_staff)) in was.staves.iter().zip(&is.staves).enumerate() {
                let had = timed(was_staff);
                let had_chords = moments(&had);
                let before = Displacement::over(&was.spanners, &had_chords);
                let chords = timed(is_staff);
                let by_chord = moments(&chords);
                let there: Vec<Spanner> = is
                    .spanners
                    .iter()
                    .filter(|line| reach(line, &by_chord).is_some())
                    .copied()
                    .collect();
                let pasted_under_a_line = || {
                    let mut notes = chords.iter().flat_map(|timed| sounded(timed.chord));
                    notes.any(|note| carried.get(&note.id).is_some_and(|&by| by != 0))
                };
                if before.0.is_empty() && there.is_empty() && !pasted_under_a_line() {
                    continue;
                }
                let (had_at, had) = (note_moments(&had), note_placements(&had));
                let (at, is_now) = (note_moments(&chords), note_placements(&chords));
                // The chords and notes of the voice being set, where it is here.
                let kept_voice = || {
                    chords
                        .iter()
                        .filter(|timed| self.keeping == Some((part, staff, timed.voice)))
                };
                let own_chords: HashSet<Id> = kept_voice().map(|timed| timed.chord.id).collect();
                let own: HashSet<Id> = kept_voice()
                    .flat_map(|timed| sounded(timed.chord).map(|note| note.id))
                    .collect();
                // Whether a line may go on over a tie.
                let grows = |line: &Spanner, tie: &Spanner| {
                    !own.contains(&tie.from)
                        || own_chords.contains(&line.from)
                        || own_chords.contains(&line.to)
                };

                let mut ties: Vec<&Spanner> = is
                    .spanners
                    .iter()
                    .filter(|tie| {
                        tie.kind == SpannerKind::Tie
                            && at.contains_key(&tie.from)
                            && at.contains_key(&tie.to)
                    })
                    .collect();
                // The octaves each note was displaced by where it stands for
                // one that was there, and its pitch then.
                let mut bases: HashMap<Id, (i8, NotePlacement)> = is_now
                    .iter()
                    .filter_map(|(&id, &now)| {
                        let base = match had.get(&id) {
                            Some(&was) => (before.at(had_at[&id]), was),
                            None => (*carried.get(&id)?, now),
                        };
                        Some((id, base))
                    })
                    .collect();
                // A split note's pieces are tied one to the next, in no order
                // in the list.
                while let Some((to, base)) = ties.iter().find_map(|tie| {
                    let base = *bases.get(&tie.from)?;
                    (!bases.contains_key(&tie.to)).then_some((tie.to, base))
                }) {
                    bases.insert(to, base);
                }

                let mut lines = there.clone();
                // The lines grown over a tie here, the latest last.
                let mut grown: Vec<Id> = Vec::new();
                loop {
                    // Of the lines the batch brought together, the one grown
                    // here wins, then the one it puts in, then the later.
                    let mut ranked: Vec<(usize, Spanner)> =
                        lines.iter().copied().enumerate().collect();
                    ranked.sort_by_key(|&(index, line)| {
                        let new = !was.spanners.iter().any(|held| held.id == line.id);
                        let from = reach(&line, &by_chord).map(|reach| reach.from);
                        let grown = grown.iter().position(|&id| id == line.id);
                        Reverse((grown, new, from, index))
                    });
                    let meet = |one: &Spanner, other: &Spanner, at: &HashMap<Id, Moment>| match (
                        reach(one, at),
                        reach(other, at),
                    ) {
                        (Some(one), Some(other)) => one.from <= other.to && other.from <= one.to,
                        _ => false,
                    };
                    let met_before = |one: &Spanner, other: &Spanner| {
                        let held = |id: Id| was.spanners.iter().find(|held| held.id == id);
                        matches!(
                            (held(one.id), held(other.id)),
                            (Some(one), Some(other)) if meet(one, other, &had_chords)
                        )
                    };
                    // Each is cut back by those ranked above it, which stay.
                    let mut cut: Vec<(usize, Spanner)> = Vec::new();
                    for (index, line) in ranked {
                        let left = cut.iter().try_fold(line, |line, (_, winner)| {
                            if meet(&line, winner, &by_chord) && !met_before(&line, winner) {
                                cut_back(line, winner, &chords, &by_chord)
                            } else {
                                Some(line)
                            }
                        });
                        cut.extend(left.map(|line| (index, line)));
                    }
                    // A changed line goes to the end of the list, where adding
                    // it again puts it.
                    let mut listed = cut.clone();
                    listed.sort_by_key(|(index, line)| (!there.contains(line), *index));
                    lines = listed.into_iter().map(|(_, line)| line).collect();

                    let shifts = Displacement::over(&lines, &by_chord);
                    let placed = |id: Id| {
                        let now = is_now[&id];
                        match bases.get(&id) {
                            Some(&(by, was)) if !given.contains(&id) && was == now => {
                                octaves_on(now, shifts.at(at[&id]).saturating_sub(by))
                            }
                            _ => now,
                        }
                    };
                    // Two entered pieces keep their pitch, so what parts them
                    // is being drawn apart.
                    let parted = ties.iter().position(|tie| {
                        let (from, to) = (tie.from, tie.to);
                        is_now[&from] == is_now[&to]
                            && (placed(from) != placed(to)
                                || !bases.contains_key(&from)
                                    && !bases.contains_key(&to)
                                    && shifts.at(at[&from]) != shifts.at(at[&to]))
                            && (!own.contains(&from)
                                || lines.iter().any(|line| {
                                    grows(line, tie)
                                        && reach(line, &by_chord).is_some_and(|reach| {
                                            let covers =
                                                |id| (reach.from..=reach.to).contains(&at[&id]);
                                            covers(from) != covers(to)
                                        })
                                }))
                    });
                    let Some(parted) = parted else {
                        let notes = chords.iter().flat_map(|timed| sounded(timed.chord));
                        let notes = notes.filter(|note| !own.contains(&note.id));
                        kept.extend(notes.filter_map(|note| {
                            let placement = placed(note.id);
                            (placement != note.placement).then_some(Command::SetPlacement {
                                note: note.id,
                                placement,
                            })
                        }));
                        break;
                    };
                    let ends = [at[&ties[parted].from], at[&ties[parted].to]];
                    // The line that wins is the one to grow.
                    let wider = cut.iter().find_map(|(_, line)| {
                        let reach = reach(line, &by_chord)?;
                        let covers = |moment| (reach.from..=reach.to).contains(&moment);
                        if covers(ends[0]) == covers(ends[1]) || !grows(line, ties[parted]) {
                            return None;
                        }
                        let from = reach.from.min(ends[0]).min(ends[1]);
                        let to = reach.to.max(ends[0]).max(ends[1]);
                        let (from, to) = end_chords(&chords, from, to, |timed| {
                            (![line.from, line.to].contains(&timed.chord.id), timed.voice)
                        })?;
                        Some(Spanner { from, to, ..*line })
                    });
                    match wider {
                        Some(line) => {
                            grown.retain(|&id| id != line.id);
                            grown.push(line.id);
                            lines.retain(|held| held.id != line.id);
                            lines.push(line);
                        }
                        // The two were drawn apart before, as a file may have
                        // them, and no line can join them now.
                        None => kept.push(Command::RemoveSpanner {
                            id: ties.remove(parted).id,
                        }),
                    }
                }
                for line in there.iter().filter(|line| !lines.contains(line)) {
                    kept.push(Command::RemoveSpanner { id: line.id });
                }
                for &spanner in lines.iter().filter(|line| !there.contains(line)) {
                    kept.push(Command::AddSpanner { spanner });
                }
            }
        }
        kept
    }

    /// `commands` on whole bars, with each line they cut put back over the
    /// notes left, and the pitches that keep every note where it stands on the
    /// page. `carried` is [`Session::held_in_place`]'s.
    pub(super) fn bars_with_lines(
        &self,
        mut commands: Vec<Command>,
        carried: &HashMap<Id, i8>,
    ) -> Vec<Command> {
        if commands.is_empty() {
            return commands;
        }
        commands.extend(self.followed_lines(&commands, true));
        // Spares the copy of the score where no pitch can change.
        if !self.score.parts.iter().any(has_octave_lines) && carried.values().all(|&by| by == 0) {
            return commands;
        }
        let mut after = self.score.clone();
        // A batch the score refuses is left for `apply` to report.
        if after.apply_all(commands.clone()).is_ok() {
            commands.extend(self.held_in_place(&after, &commands, carried));
        }
        commands
    }

    /// Moves the chords `commands` puts in at `entered`, each a place in the
    /// batch and the part, staff and moment it comes to stand at, by the
    /// octaves the lines there displace it once the batch is in, so that it is
    /// drawn where it was spelled for. The batch itself can move those lines.
    pub(super) fn entered_under_lines(
        &self,
        commands: &mut [Command],
        entered: &[(usize, usize, usize, (usize, Beats))],
    ) {
        if entered.is_empty() || !self.score.parts.iter().any(has_octave_lines) {
            return;
        }
        let mut after = self.score.clone();
        // A batch the score refuses is left for `apply` to report.
        if after.apply_all(commands.to_vec()).is_err() {
            return;
        }
        let mut staves = HashMap::new();
        for &(index, part, staff, moment) in entered {
            let by = staves
                .entry((part, staff))
                .or_insert_with(|| Displacement::of(&after, part, staff))
                .at(moment);
            if let Some(Command::InsertEvent {
                event: Event::Chord(chord),
                ..
            }) = commands.get_mut(index)
            {
                for note in &mut chord.notes {
                    note.placement = octaves_on(note.placement, by);
                }
            }
        }
    }

    /// The octaves the first note `entry` puts in is displaced by once it is
    /// in. `None` where its part has no octave line, or it enters no note.
    pub(super) fn shift_of_entered(&self, spot: Spot, entry: &Entry) -> Option<i8> {
        let id = *entry.entered.first()?;
        if !self
            .score
            .parts
            .get(spot.part)
            .is_some_and(has_octave_lines)
        {
            return None;
        }
        let mut after = self.score.clone();
        after.apply_all(entry.commands.clone()).ok()?;
        let chords = timed(after.parts.get(spot.part)?.staves.get(spot.staff)?);
        let moment = *note_moments(&chords).get(&id)?;
        Some(Displacement::of(&after, spot.part, spot.staff).at(moment))
    }

    fn line_picks(&self, held: &[Source]) -> Picks {
        let (pedals, others): (Vec<Source>, Vec<Source>) = held
            .iter()
            .partition(|&&source| self.pedal_ink(source).is_some());
        // The ink of a pedal names the event it hangs on, which is not held.
        let ids: Vec<Id> = others.iter().map(|source| source.id).collect();
        let lines = self.held(&ids).lines;
        if !held.is_empty() && ids.iter().all(|id| lines.contains(id)) {
            Picks::Lines { ids: lines, pedals }
        } else {
            Picks::Notes(ids)
        }
    }

    /// The octave lines among those held by themselves, by staff.
    fn held_lines(&self, lines: &[Id]) -> Vec<Aim> {
        let mut aims = Vec::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            for (staff, held) in held.staves.iter().enumerate() {
                let had = self.octave_lines(part, &moments(&timed(held)));
                let there: Vec<Spanner> = had
                    .iter()
                    .filter(|line| lines.contains(&line.id))
                    .copied()
                    .collect();
                if !there.is_empty() {
                    aims.push(Aim {
                        part,
                        staff,
                        had,
                        there,
                        over: None,
                    });
                }
            }
        }
        aims
    }

    /// Where a line over the held notes goes: one for each staff with a held
    /// pitched note, from its first held chord to its last and on over ties.
    fn held_stretches(&self, ids: &[Id]) -> Vec<Aim> {
        let held: HashSet<Id> = self.held(ids).chords.into_iter().collect();
        let mut aims = Vec::new();
        for (part, written) in self.score.parts.iter().enumerate() {
            for (staff, written_staff) in written.staves.iter().enumerate() {
                let chords = timed(written_staff);
                let picked = || chords.iter().filter(|timed| held.contains(&timed.chord.id));
                let pitched = picked()
                    .flat_map(|timed| &timed.chord.notes)
                    .any(|note| matches!(note.placement, NotePlacement::Pitched(_)));
                if !pitched {
                    continue;
                }
                let all = picked().map(|timed| timed.moment);
                let (Some(mut from), Some(mut to)) = (all.clone().min(), all.max()) else {
                    continue;
                };

                (from, to) = over_ties(&written.spanners, &note_moments(&chords), (from, to));

                // Even a chord not held may be an end, since either of two at a
                // moment covers the same notes.
                let Some((first, last)) = end_chords(&chords, from, to, |timed| {
                    (!held.contains(&timed.chord.id), timed.voice)
                }) else {
                    continue;
                };

                let by_chord = moments(&chords);
                let had = self.octave_lines(part, &by_chord);
                let reaching = |wanted: fn(Reach, Moment, Moment) -> bool| -> Vec<Spanner> {
                    had.iter()
                        .filter(|line| {
                            reach(line, &by_chord).is_some_and(|reach| wanted(reach, from, to))
                        })
                        .copied()
                        .collect()
                };
                let there = reaching(|reach, from, to| (reach.from, reach.to) == (from, to));
                let clear = reaching(|reach, from, to| reach.to < from || to < reach.from);
                // The kind is the one asked for, set where the line is drawn.
                let line = Spanner::new(SpannerKind::OctaveLine { octaves: 0 }, first, last);
                aims.push(Aim {
                    part,
                    staff,
                    had,
                    there,
                    over: Some((line, clear)),
                });
            }
        }
        aims
    }

    fn octave_aims(&self, held: &[Source]) -> Vec<Aim> {
        match self.line_picks(held) {
            Picks::Lines { ids, .. } => self.held_lines(&ids),
            Picks::Notes(ids) => self.held_stretches(&ids),
        }
    }

    fn octave_toggle(&self, held: &[Source], octaves: i8) -> Vec<Command> {
        let wanted = SpannerKind::OctaveLine { octaves };
        let turned = |line: Spanner| Spanner {
            kind: wanted,
            ..line
        };
        let aims = self.octave_aims(held);
        let take_off = aims.iter().all(|aim| aim.has(octaves));

        let mut commands = Vec::new();
        for aim in aims {
            let there = &aim.there;
            let lines: Vec<Spanner> = if take_off {
                aim.had
                    .into_iter()
                    .filter(|line| !(there.contains(line) && line.kind == wanted))
                    .collect()
            } else {
                match aim.over {
                    None => aim
                        .had
                        .into_iter()
                        .map(|line| {
                            if there.contains(&line) {
                                turned(line)
                            } else {
                                line
                            }
                        })
                        .collect(),
                    Some(_) if there.iter().any(|line| line.kind == wanted) => continue,
                    Some((line, mut clear)) => {
                        // One over the same notes stays the same line.
                        clear.push(turned(there.first().copied().unwrap_or(line)));
                        clear
                    }
                }
            };
            commands.extend(self.with_octave_lines(aim.part, aim.staff, &lines));
        }
        commands
    }

    fn trill_aims(&self, held: &[Source]) -> Vec<TrillAim> {
        let ids = match self.line_picks(held) {
            Picks::Lines { ids, .. } => {
                return self
                    .lines()
                    .filter(|line| line.kind == SpannerKind::TrillLine && ids.contains(&line.id))
                    .map(|&line| TrillAim {
                        there: vec![line],
                        line,
                        overlapped: Vec::new(),
                    })
                    .collect();
            }
            Picks::Notes(ids) => ids,
        };
        let held: HashSet<Id> = self.held(&ids).chords.into_iter().collect();
        let mut aims = Vec::new();
        for written in &self.score.parts {
            for staff in &written.staves {
                let chords = timed(staff);
                // The first and last held chord of each voice.
                let mut voices: BTreeMap<u8, [(Moment, Id); 2]> = BTreeMap::new();
                for timed in chords.iter().filter(|timed| held.contains(&timed.chord.id)) {
                    let here = (timed.moment, timed.chord.id);
                    let ends = voices.entry(timed.voice).or_insert([here; 2]);
                    *ends = [ends[0].min(here), ends[1].max(here)];
                }
                if voices.is_empty() {
                    continue;
                }
                let by_chord: HashMap<Id, (Moment, u8)> = chords
                    .iter()
                    .map(|timed| (timed.chord.id, (timed.moment, timed.voice)))
                    .collect();
                for (voice, [(from, first), (to, last)]) in voices {
                    let mut there = Vec::new();
                    let mut overlapped = Vec::new();
                    for &line in &written.spanners {
                        if line.kind != SpannerKind::TrillLine {
                            continue;
                        }
                        let (Some(&(one, of)), Some(&(other, _))) =
                            (by_chord.get(&line.from), by_chord.get(&line.to))
                        else {
                            continue;
                        };
                        let (start, end) = (one.min(other), one.max(other));
                        if of != voice || end < from || to < start {
                            continue;
                        }
                        if (start, end) == (from, to) {
                            there.push(line);
                        } else {
                            overlapped.push(line);
                        }
                    }
                    aims.push(TrillAim {
                        there,
                        line: Spanner::new(SpannerKind::TrillLine, first, last),
                        overlapped,
                    });
                }
            }
        }
        aims
    }

    /// Draws or takes off trill lines, each with the `tr` it starts at.
    fn trill_toggle(&self, held: &[Source]) -> Vec<Command> {
        let aims = self.trill_aims(held);
        let take_off = aims.iter().all(|aim| !aim.there.is_empty());
        let ornament = |chord: Id| match self.event_of(chord) {
            Some(Event::Chord(chord)) => chord.ornament,
            _ => None,
        };

        let mut commands = Vec::new();
        // What each chord touched is to carry, so that one that loses a line
        // and starts another gets one command.
        let mut signs: BTreeMap<Id, Option<Ornament>> = BTreeMap::new();
        for aim in aims {
            if !take_off && !aim.there.is_empty() {
                continue;
            }
            let gone = if take_off { aim.there } else { aim.overlapped };
            for line in gone {
                commands.push(Command::RemoveSpanner { id: line.id });
                if ornament(line.from).is_some_and(|sign| sign.kind == OrnamentKind::Trill) {
                    signs.entry(line.from).or_insert(None);
                }
            }
            if take_off {
                continue;
            }
            let chord = aim.line.from;
            commands.push(Command::AddSpanner { spanner: aim.line });
            let kind = OrnamentKind::Trill;
            let sign = Ornament {
                kind,
                ..ornament(chord).unwrap_or(Ornament::new(kind))
            };
            signs.insert(chord, Some(sign));
        }
        commands.extend(
            signs
                .into_iter()
                .filter(|&(chord, sign)| ornament(chord) != sign)
                .map(|(chord, ornament)| Command::SetOrnament { chord, ornament }),
        );
        commands
    }

    /// Where `source` names a direction of a pedal.
    fn pedal_ink(&self, source: Source) -> Option<(EventAt, usize)> {
        let (Attached::Direction, index) = source.attachment()? else {
            return None;
        };
        let (Located::Chord(at) | Located::Rest(at)) = self.score.locate(source.id)? else {
            return None;
        };
        let direction = self.score.event(at)?.directions().get(index)?;
        is_pedal(&direction.kind).then_some((at, index))
    }

    /// The pedals with a mark among `sources`, each once.
    pub(super) fn picked_pedals(
        &self,
        sources: impl IntoIterator<Item = Source>,
    ) -> Vec<Vec<PedalMark<'_>>> {
        let mut picked: Vec<Vec<PedalMark>> = Vec::new();
        for source in sources {
            let Some((at, index)) = self.pedal_ink(source) else {
                continue;
            };
            let found = staff_pedals(
                &self.score.parts[at.part].staves[at.staff],
                self.is_sung(at.part, at.staff),
            )
            .into_iter()
            .find(|pedal| {
                pedal
                    .iter()
                    .any(|mark| mark.event == source.id && mark.index == index)
            });
            if let Some(found) = found
                && !picked.iter().any(|pedal| {
                    (pedal[0].event, pedal[0].index) == (found[0].event, found[0].index)
                })
            {
                picked.push(found);
            }
        }
        picked
    }

    /// The lowest drawn staff of a part with an event in both bars.
    fn pedal_staff(&self, part: usize, bars: [usize; 2]) -> Option<usize> {
        let first = BarAt {
            part: 0,
            staff: 0,
            measure: bars[0],
        };
        let stack = BarRange {
            stack: true,
            ..BarRange::one(first)
        };
        self.covered(&stack)
            .into_iter()
            .filter(|drawn| drawn.staff.part == part)
            .map(|drawn| drawn.staff.staff)
            .filter(|&staff| {
                let measures = &self.score.parts[part].staves[staff].measures;
                bars.iter().all(|&bar| {
                    measures.get(bar).is_some_and(|measure| {
                        measure.voices.iter().any(|voice| !voice.events.is_empty())
                    })
                })
            })
            .max()
    }

    fn pedal_aims(&self, ids: &[Id]) -> Vec<PedalAim<'_>> {
        let holds = self.held(ids);
        let held: HashSet<Id> = holds.chords.into_iter().chain(holds.rests).collect();
        let mut aims = Vec::new();
        for (part, written) in self.score.parts.iter().enumerate() {
            let mut stretch: Option<(Moment, Moment)> = None;
            for staff in &written.staves {
                let mut time = TimeSignature::new(4, 4);
                for (bar, measure) in staff.measures.iter().enumerate() {
                    if let Some(stated) = &measure.attributes.time {
                        time = stated.clone();
                    }
                    for voice in &measure.voices {
                        let mut onset = Beats::default();
                        for event in &voice.events {
                            let end = onset + event.whole_notes(&time);
                            if held.contains(&event.id()) {
                                let (from, to) = ((bar, onset), (bar, end));
                                stretch = Some(stretch.map_or((from, to), |(first, last)| {
                                    (first.min(from), last.max(to))
                                }));
                            }
                            onset = end;
                        }
                    }
                }
            }
            let Some((from, to)) = stretch else {
                continue;
            };
            let Some(staff) = self.pedal_staff(part, [from.0, to.0]) else {
                continue;
            };
            let under = &written.staves[staff];
            let sung = self.is_sung(part, staff);
            let pedals: Vec<Vec<PedalMark>> = staff_pedals(under, sung)
                .into_iter()
                .filter(|pedal| pedal[0].below != sung)
                .collect();
            let lengths = bar_lengths(under);
            let there = pedals.iter().position(|pedal| {
                pedal[0].at == barred(from, &lengths)
                    && pedal.last().is_some_and(|up| {
                        *up.kind == DirectionKind::PedalUp && up.at == barred(to, &lengths)
                    })
            });
            aims.push(PedalAim {
                part,
                staff,
                sung,
                from,
                to,
                pedals,
                there,
            });
        }
        aims
    }

    /// Writes a new pedal for `aim`, in place of those it overlaps by more
    /// than a moment.
    fn draw_pedal(&self, aim: &PedalAim, line: bool, rewritten: &mut Rewritten) -> Option<()> {
        let &PedalAim {
            part,
            staff,
            sung,
            from,
            to,
            ..
        } = aim;
        let under = &self.score.parts[part].staves[staff];
        let lengths = bar_lengths(under);
        let (start, stop) = (barred(from, &lengths), barred(to, &lengths));
        let mut gone = HashSet::new();
        for pedal in &aim.pedals {
            let down = pedal[0].at;
            let overlaps = match pedal.last() {
                Some(up) if *up.kind == DirectionKind::PedalUp => down < stop && start < up.at,
                // One never released has only the moment it goes down at.
                _ => start <= down && down < stop,
            };
            if overlaps {
                for mark in pedal {
                    self.slots(rewritten, mark.event)[mark.index] = None;
                    gone.insert((mark.event, mark.index));
                }
            }
        }

        // Pedals pair in the order their marks are collected, bar by bar and
        // voice by voice. So a new mark goes in the voice of the one before it
        // in its bar, else of the one after it, or another pedal could come to
        // stand between the two of the new one, or the new one between its two.
        let marks = pedal_marks(under, sung);
        let voice_in = |moment| voice_among(&marks, moment, !sung, &gone);
        let (events, _) = self.sounding(part, staff, from.0)?;
        let of = |events: &[Sounding<'_>], voice: u8| -> Vec<usize> {
            (0..events.len())
                .filter(|&at| events[at].voice == voice)
                .collect()
        };
        let in_voice: Vec<Sounding> = voice_in(from)
            .map(|voice| of(&events, voice))
            .unwrap_or_default()
            .into_iter()
            .map(|at| events[at])
            .collect();
        let down = *host(&in_voice, from.1).or_else(|| host(&events, from.1))?;

        let (events, _) = self.sounding(part, staff, to.0)?;
        let voice = if to.0 == from.0 {
            down.voice
        } else {
            voice_in(to).unwrap_or(down.voice)
        };
        let voice = if of(&events, voice).is_empty() {
            events.iter().map(|sounding| sounding.voice).min()?
        } else {
            voice
        };
        let in_voice: Vec<Sounding> = of(&events, voice)
            .into_iter()
            .map(|at| events[at])
            .collect();
        let up = *host(&in_voice, to.1)?;

        put_pedal(
            self.slots(rewritten, down.event.id()),
            down.onset,
            unplaced(DirectionKind::PedalDown { line }, from.1 - down.onset),
            sung,
        );
        put_pedal(
            self.slots(rewritten, up.event.id()),
            up.onset,
            unplaced(DirectionKind::PedalUp, to.1 - up.onset),
            sung,
        );
        Some(())
    }

    fn pedal_toggle(&self, held: &[Source], line: bool) -> Option<Vec<Command>> {
        let mut rewritten = Rewritten::new();
        let take_off = |pedal: &[PedalMark], rewritten: &mut Rewritten| {
            for mark in pedal {
                self.slots(rewritten, mark.event)[mark.index] = None;
            }
        };
        let turn = |pedal: &[PedalMark], rewritten: &mut Rewritten| {
            let kind = DirectionKind::PedalDown { line };
            for mark in pedal {
                if matches!(mark.kind, DirectionKind::PedalDown { .. })
                    && *mark.kind != kind
                    && let Some(direction) = &mut self.slots(rewritten, mark.event)[mark.index]
                {
                    direction.kind = kind.clone();
                }
            }
        };
        match self.line_picks(held) {
            Picks::Lines { pedals, .. } => {
                let picked = self.picked_pedals(pedals);
                let all = picked.iter().all(|pedal| drawn_as_line(pedal) == line);
                for pedal in &picked {
                    if all {
                        take_off(pedal, &mut rewritten);
                    } else {
                        turn(pedal, &mut rewritten);
                    }
                }
            }
            Picks::Notes(ids) => {
                let aims = self.pedal_aims(&ids);
                let all = aims.iter().all(|aim| aim.line() == Some(line));
                for aim in &aims {
                    match aim.there {
                        Some(there) if all => take_off(&aim.pedals[there], &mut rewritten),
                        Some(there) => turn(&aim.pedals[there], &mut rewritten),
                        None => self.draw_pedal(aim, line, &mut rewritten)?,
                    }
                }
            }
        }
        Some(marks::set_directions(rewritten).collect())
    }

    /// Draws the line over what is held, or takes it off where it is already
    /// there. With such lines alone held, turns them to `kind`, or takes them
    /// off where all have it. A line held alone turns only into another of its
    /// family: an octave line into an octave line, a pedal into a pedal.
    ///
    /// An octave line goes over each held staff with a pitched note, from the
    /// first held chord to the last, and on over ties. It replaces the octave
    /// lines it overlaps, and no note moves on the page: the pitches do.
    ///
    /// A trill line goes over each held voice, from its first held chord to its
    /// last, with a `tr` on the first. It replaces those of the voice it
    /// overlaps, and each line that goes takes its `tr` with it.
    ///
    /// A pedal goes under the lowest staff of each held part, from the start of
    /// the first held chord or rest to the end of the last, in place of those
    /// it overlaps.
    ///
    /// Dashed slurs are made as [`Session::slur_toggle`] makes plain ones, and
    /// a plain one there is dashed; with slurs alone held, those are dashed, or
    /// made plain where all are.
    ///
    /// A line or line bracket goes beside the top held staff of each part, over
    /// the held chords and rests of its lowest held voice, going on from words
    /// at its start. Chosen again it comes off; another of the four turns it.
    ///
    /// `None` where nothing would change.
    pub fn line_toggle(&self, held: &[Source], kind: LineKind) -> Option<Vec<Command>> {
        let commands = match kind.family() {
            Family::Octave(octaves) => self.octave_toggle(held, octaves),
            Family::Trill => self.trill_toggle(held),
            Family::Pedal { line } => self.pedal_toggle(held, line)?,
            Family::Glissando(line) => self.glissando_toggle(held, line),
            Family::DashedSlur => return self.dashed_slur_toggle(held),
            Family::Direction => return self.direction_line_toggle(held, kind),
        };
        (!commands.is_empty()).then_some(commands)
    }

    /// The glissandi a line command is about: the held ones, or one from each
    /// held note to the note the next chord has in its place, by those already
    /// there.
    fn glissando_aims(&self, held: &[Source]) -> Vec<GlissandoAim> {
        let there = || {
            self.lines()
                .filter(|line| matches!(line.kind, SpannerKind::Glissando { .. }))
        };
        match self.line_picks(held) {
            Picks::Lines { ids, .. } => there()
                .filter(|line| ids.contains(&line.id))
                .map(|&line| GlissandoAim {
                    there: Some(line),
                    from: line.from,
                    to: line.to,
                })
                .collect(),
            Picks::Notes(ids) => self
                .glissando_notes(&ids)
                .into_iter()
                .map(|(from, to)| GlissandoAim {
                    there: there()
                        .find(|line| line.from == from && line.to == to)
                        .copied(),
                    from,
                    to,
                })
                .collect(),
        }
    }

    /// Draws the glissandi as `line`, or takes them off where all are.
    fn glissando_toggle(&self, held: &[Source], line: GlissandoLine) -> Vec<Command> {
        let aims = self.glissando_aims(held);
        let take_off = aims.iter().all(|aim| aim.is(line));
        let mut commands = Vec::new();
        for aim in aims.iter().filter(|aim| take_off || !aim.is(line)) {
            let mut spanner = Spanner::new(SpannerKind::Glissando { line }, aim.from, aim.to);
            if let Some(there) = aim.there {
                commands.push(Command::RemoveSpanner { id: there.id });
                // One turned into another kind stays selected.
                spanner.id = there.id;
            }
            if !take_off {
                commands.push(Command::AddSpanner { spanner });
            }
        }
        commands
    }

    /// The kinds [`Session::line_toggle`] would take off: what the menu ticks.
    pub fn line_marks(&self, held: &[Source]) -> Vec<LineKind> {
        let octave_aims = self.octave_aims(held);
        let trills = self.trill_aims(held);
        // Whether each pedal acted on is a line, or `None` where one is to be
        // drawn.
        let pedals: Vec<Option<bool>> = match self.line_picks(held) {
            Picks::Lines { pedals, .. } => self
                .picked_pedals(pedals)
                .iter()
                .map(|pedal| Some(drawn_as_line(pedal)))
                .collect(),
            Picks::Notes(ids) => self.pedal_aims(&ids).iter().map(PedalAim::line).collect(),
        };
        let glissandi = self.glissando_aims(held);
        let direction_lines = self.direction_line_marks(held);
        LineKind::OFFERED
            .into_iter()
            .filter(|kind| match kind.family() {
                Family::Octave(octaves) => {
                    !octave_aims.is_empty() && octave_aims.iter().all(|aim| aim.has(octaves))
                }
                Family::Trill => {
                    !trills.is_empty() && trills.iter().all(|aim| !aim.there.is_empty())
                }
                Family::Pedal { line } => {
                    !pedals.is_empty() && pedals.iter().all(|&held| held == Some(line))
                }
                Family::Glissando(line) => {
                    !glissandi.is_empty() && glissandi.iter().all(|aim| aim.is(line))
                }
                Family::DashedSlur => self.dashed_slurs_there(held),
                Family::Direction => direction_lines.contains(kind),
            })
            .collect()
    }

    /// What puts back the slurs, octave lines and trill lines that `commands`
    /// take off with an end that leaves the score, over what is left of their
    /// notes. The pitches are [`Session::held_in_place`]'s to settle. A trill line that
    /// loses the chord with its `tr` hands the sign to its new start, unless
    /// that has an ornament of its own.
    pub(super) fn followed_lines(&self, commands: &[Command], whole_bars: bool) -> Vec<Command> {
        let mut taken: HashSet<Id> = commands
            .iter()
            .filter_map(|command| match command {
                Command::RemoveSpanner { id } => Some(*id),
                _ => None,
            })
            .collect();
        // Insert takes a line off and puts it back itself.
        for command in commands {
            if let Command::AddSpanner { spanner } = command {
                taken.remove(&spanner.id);
            }
        }
        let lines: Vec<(usize, Spanner)> = self
            .score
            .parts
            .iter()
            .enumerate()
            .flat_map(|(part, held)| held.spanners.iter().map(move |line| (part, *line)))
            .filter(|(_, line)| {
                matches!(
                    line.kind,
                    SpannerKind::Slur | SpannerKind::OctaveLine { .. } | SpannerKind::TrillLine
                ) && taken.contains(&line.id)
            })
            .collect();
        if lines.is_empty() {
            return Vec::new();
        }
        let mut after = self.score.clone();
        // A batch the score refuses is left for `apply` to report.
        if after.apply_all(commands.to_vec()).is_err() {
            return Vec::new();
        }
        let chord = |score: &Score, id: Id| match score.locate(id) {
            Some(Located::Chord(at)) => match score.event(at) {
                Some(Event::Chord(chord)) => Some(chord.ornament),
                _ => None,
            },
            _ => None,
        };
        let mut kept = Vec::new();
        for (part, line) in lines {
            let was = &self.score.parts[part];
            let Some(spanner) = followed(was, &after.parts[part], line, whole_bars) else {
                continue;
            };
            kept.push(Command::AddSpanner { spanner });
            if line.kind == SpannerKind::TrillLine
                && chord(&after, line.from).is_none()
                && chord(&after, spanner.from) == Some(None)
                && let Some(sign) = chord(&self.score, line.from)
                    .flatten()
                    .filter(|sign| sign.kind == OrnamentKind::Trill)
            {
                kept.push(Command::SetOrnament {
                    chord: spanner.from,
                    ornament: Some(sign),
                });
            }
        }
        kept
    }

    /// The commands that take off the lines among `ids`.
    pub(super) fn lines_removed(&self, ids: &HashSet<Id>) -> Vec<Command> {
        let mut commands = Vec::new();
        for (part, held) in self.score.parts.iter().enumerate() {
            if !held.spanners.iter().any(|line| ids.contains(&line.id)) {
                continue;
            }
            for (staff, held) in held.staves.iter().enumerate() {
                let had = self.octave_lines(part, &moments(&timed(held)));
                let kept: Vec<Spanner> = had
                    .iter()
                    .filter(|line| !ids.contains(&line.id))
                    .copied()
                    .collect();
                if kept.len() < had.len() {
                    commands.extend(self.with_octave_lines(part, staff, &kept));
                }
            }
        }
        // Trill lines and glissandi move no pitch, nor does an octave line the
        // engraver does not read.
        for line in self.lines().filter(|line| ids.contains(&line.id)) {
            let removal = Command::RemoveSpanner { id: line.id };
            if !commands.contains(&removal) {
                commands.push(removal);
            }
        }
        commands
    }

    /// The line with ink named `source`, where it has two ends to move.
    fn gripped(&self, source: Source) -> Option<Gripped<'_>> {
        match source.attachment() {
            None => self.gripped_spanner(source.id),
            Some((Attached::Direction, _)) => {
                if let Some(wedge) = self.picked_hairpins(std::iter::once(source)).pop() {
                    let stop = wedge.stop?;
                    let Some(Located::Chord(at) | Located::Rest(at)) =
                        self.score.locate(wedge.start.event)
                    else {
                        return None;
                    };
                    let tip = |end: crate::hairpins::End| Tip {
                        staff: at.staff,
                        voice: end.voice,
                        moment: end.at,
                    };
                    // Ink is named by the start, also past a system break; the
                    // stop names only the ink of a stop the engraver found no
                    // start for.
                    let names = [wedge.start, stop]
                        .map(|end| Source::attached(end.event, Attached::Direction, end.index));
                    return Some(Gripped {
                        part: at.part,
                        tips: [tip(wedge.start), tip(stop)],
                        names: names.into(),
                        shape: Shape::Hairpin(wedge),
                    });
                }
                let (at, _) = self.pedal_ink(source)?;
                let pedal = self.picked_pedals([source]).pop()?;
                let (down, up) = (pedal[0], *pedal.last()?);
                if *up.kind != DirectionKind::PedalUp {
                    return None;
                }
                let tip = |mark: PedalMark| Tip {
                    staff: at.staff,
                    voice: mark.voice,
                    moment: mark.moment,
                };
                let names = vec![Source::attached(
                    down.event,
                    Attached::Direction,
                    down.index,
                )];
                Some(Gripped {
                    part: at.part,
                    tips: [tip(down), tip(up)],
                    names,
                    shape: Shape::Pedal(pedal),
                })
            }
            Some(_) => None,
        }
    }

    /// A slur, octave line or trill line with both ends on chords.
    fn gripped_spanner(&self, id: Id) -> Option<Gripped<'_>> {
        let (part, mut line) = self
            .score
            .parts
            .iter()
            .enumerate()
            .find_map(|(part, held)| {
                let line = held.spanners.iter().find(|line| line.id == id)?;
                Some((part, *line))
            })?;
        // A slur from a grace note is left alone, since no command can put one
        // back.
        let tip = |chord: Id| {
            let Located::Chord(at) = self.score.locate(chord)? else {
                return None;
            };
            let measure = &self.score.parts[at.part].staves[at.staff].measures[at.measure];
            Some(Tip {
                staff: at.staff,
                voice: measure.voices[at.voice].number,
                moment: (at.measure, self.onset_of(at)?),
            })
        };
        let mut tips = [tip(line.from)?, tip(line.to)?];
        if tips[1].moment < tips[0].moment {
            tips.swap(0, 1);
            std::mem::swap(&mut line.from, &mut line.to);
        }
        let one_staff = tips[0].staff == tips[1].staff;
        let shape = match line.kind {
            SpannerKind::Slur => Shape::Slur(line),
            SpannerKind::OctaveLine { octaves } if one_staff && octaves != 0 => Shape::Octave(line),
            SpannerKind::TrillLine if one_staff => Shape::Trill(line),
            _ => return None,
        };
        Some(Gripped {
            part,
            tips,
            names: vec![Source::new(id)],
            shape,
        })
    }

    /// How far `point` is from an end of a line as drawn, where it is on the
    /// line's ink in the system with that end's bar, and within the end's
    /// reach. The second number tells apart two ends equally far, which slack
    /// past both can make.
    fn end_reach(
        &self,
        line: &Gripped,
        end: GripEnd,
        page: usize,
        point: Point,
        slack: f32,
        metrics: &Metrics,
    ) -> Option<(f32, f32)> {
        let tip = line.tips[end as usize];
        // Only the system with the end's bar: elsewhere the line is cut.
        let (on, system, _) = self.drawn_moment(tip.moment.0, tip.moment.1)?;
        if on != page {
            return None;
        }
        let ink: Vec<&Mark> = system
            .marks()
            .filter(|mark| {
                mark.source
                    .is_some_and(|source| line.names.contains(&source))
            })
            .collect();
        let under = |mark: &Mark| widened(hit::bounds(mark, metrics), slack).contains(point);

        // The sign and the star of a sign pedal are its two ends, whole.
        if let Shape::Pedal(pedal) = &line.shape
            && !drawn_as_line(pedal)
        {
            let sign = match end {
                GripEnd::From => "keyboardPedalPed",
                GripEnd::To => "keyboardPedalUp",
            };
            let mark = ink.iter().find(|mark| {
                matches!(&mark.kind, MarkKind::Glyph(glyph) if glyph.glyph == sign) && under(mark)
            })?;
            let rect = hit::bounds(mark, metrics);
            return Some((0.0, (point.x - (rect.left + rect.right) * 0.5).abs()));
        }
        if !ink.iter().any(|mark| under(mark)) {
            return None;
        }

        let curve = matches!(line.shape, Shape::Slur(_));
        let points: Vec<Point> = ink
            .iter()
            .flat_map(|mark| match &mark.kind {
                MarkKind::Path(shape) if curve => match shape.path.commands[..] {
                    [
                        PathCommand::MoveTo(from),
                        PathCommand::CubicTo { to, .. },
                        ..,
                    ] => vec![from, to],
                    _ => Vec::new(),
                },
                _ => {
                    let rect = hit::bounds(mark, metrics);
                    let y = (rect.top + rect.bottom) * 0.5;
                    vec![Point::new(rect.left, y), Point::new(rect.right, y)]
                }
            })
            .collect();
        let first = *points.iter().min_by(|a, b| a.x.total_cmp(&b.x))?;
        let last = *points.iter().max_by(|a, b| a.x.total_cmp(&b.x))?;
        let true_end = match end {
            GripEnd::From => first,
            GripEnd::To => last,
        };
        let reach = ((last.x - first.x) / 3.0).min(1.0);
        let mut away = (point.x.clamp(first.x, last.x) - true_end.x).abs();
        // A curve rises from its ends, so height tells too. The others are
        // level, and their ink bounds it.
        if curve {
            away = away.hypot(((point.y - true_end.y).abs() - slack).max(0.0));
        }
        (away <= reach).then_some((away, (point.x - true_end.x).abs()))
    }

    /// The end of a line that a press at `point` takes hold of: that of a
    /// hairpin, slur, octave line, trill line or pedal within a staff space of
    /// it, or a third of the line's length where that is less. The sign and the
    /// star are the ends of a sign pedal. Where a line is cut at a system break
    /// it has no end.
    ///
    /// `None` where a click at `point` would pick something else, or away from
    /// every end.
    pub fn line_grip(&self, page: usize, point: Point, slack: f32) -> Option<LineGrip> {
        let drawn = self.layout.pages.get(page)?;
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines);
        let of_a_line = |target: &Target| {
            matches!(
                target.role,
                MarkRole::Hairpin
                    | MarkRole::Slur
                    | MarkRole::OctaveLine
                    | MarkRole::TrillLine
                    | MarkRole::Pedal
            )
        };
        let under: Vec<Target> = hit::targets(drawn, &metrics)
            .into_iter()
            .filter(|target| widened(target.rect, slack).contains(point))
            .collect();
        if !of_a_line(under.first()?) {
            return None;
        }

        // Where lines lie over one another, the nearest end of any of them.
        let mut seen = HashSet::new();
        under
            .iter()
            .filter(|target| of_a_line(target) && seen.insert(target.source))
            .filter_map(|target| self.gripped(target.source))
            .flat_map(|line| {
                [GripEnd::From, GripEnd::To]
                    .into_iter()
                    .filter_map(|end| {
                        let away = self.end_reach(&line, end, page, point, slack, &metrics)?;
                        let line = line.names[0];
                        Some((
                            away,
                            LineGrip {
                                line,
                                end,
                                at: point,
                            },
                        ))
                    })
                    .collect::<Vec<_>>()
            })
            .min_by(|(a, _), (b, _)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, grip)| grip)
    }

    /// The other lines of `line`'s kind that are before and after it on its
    /// staff, hairpins of its voice and pedals of its side only. Slurs have no
    /// such limit.
    fn limits(&self, line: &Gripped) -> Limits {
        let part = &self.score.parts[line.part];
        let staff = &part.staves[line.tips[0].staff];
        let lengths = bar_lengths(staff);
        let at = |moment: Moment| barred(moment, &lengths);
        // The others, as where each starts and ends.
        let others: Vec<(Moment, Moment)> = match &line.shape {
            Shape::Slur(_) => Vec::new(),
            Shape::Octave(own) | Shape::Trill(own) => {
                let chords = moments(&timed(staff));
                part.spanners
                    .iter()
                    .filter(|other| {
                        other.id != own.id
                            && discriminant(&other.kind) == discriminant(&own.kind)
                            && !matches!(other.kind, SpannerKind::OctaveLine { octaves: 0 })
                    })
                    .filter_map(|other| {
                        let (&one, &two) = (chords.get(&other.from)?, chords.get(&other.to)?);
                        Some((one.min(two), one.max(two)))
                    })
                    .collect()
            }
            Shape::Hairpin(own) => wedges(staff)
                .0
                .iter()
                .filter(|other| {
                    other.voice == own.voice
                        && (other.start.event, other.start.index)
                            != (own.start.event, own.start.index)
                })
                .map(|other| {
                    let start = at(other.start.at);
                    (start, other.stop.map_or(start, |stop| at(stop.at)))
                })
                .collect(),
            Shape::Pedal(own) => staff_pedals(staff, self.is_sung(line.part, line.tips[0].staff))
                .iter()
                .filter(|other| {
                    other[0].below == own[0].below
                        && (other[0].event, other[0].index) != (own[0].event, own[0].index)
                })
                .map(|other| {
                    let start = other[0].at;
                    let up = other
                        .last()
                        .filter(|mark| *mark.kind == DirectionKind::PedalUp);
                    (start, up.map_or(start, |mark| mark.at))
                })
                .collect(),
        };

        let [from, to] = line.tips.map(|tip| at(tip.moment));
        // Two that keep a length may meet; two that cover their ends may not.
        let meets = line.keeps_length();
        Limits {
            lo: others
                .iter()
                .map(|&(_, end)| end)
                .filter(|&end| end < from || meets && end == from)
                .max(),
            hi: others
                .iter()
                .map(|&(start, _)| start)
                .filter(|&start| start > to || meets && start == to)
                .min(),
        }
    }

    /// The moments `end` of `line` may be dropped at: chords of its voice for a
    /// slur or a trill line, chords of its staff for an octave line, and for a
    /// hairpin every event of its staff, for a pedal of its part, and for the
    /// later end of either each barline. None of them passes the other end or `limits`, but for the
    /// moment it stands at now, which may be none of these.
    fn end_stops(&self, line: &Gripped, end: GripEnd, limits: &Limits) -> BTreeSet<Moment> {
        let tip = line.tips[end as usize];
        let staff = &self.score.parts[line.part].staves[tip.staff];
        let lengths = bar_lengths(staff);
        let candidates = match line.shape {
            Shape::Slur(_) | Shape::Octave(_) | Shape::Trill(_) => timed(staff)
                .iter()
                .filter(|timed| matches!(line.shape, Shape::Octave(_)) || timed.voice == tip.voice)
                .map(|timed| timed.moment)
                .collect(),
            Shape::Hairpin(_) => onsets(staff, end == GripEnd::To),
            // Written under the lowest staff, a pedal is for all of them.
            Shape::Pedal(_) => {
                let staves = &self.score.parts[line.part].staves;
                let mut moments: BTreeSet<Moment> = staves
                    .iter()
                    .flat_map(|staff| onsets(staff, end == GripEnd::To))
                    .collect();
                let empty = |bar: usize| {
                    let voices = staff.measures.get(bar).map(|measure| &measure.voices);
                    voices.is_none_or(|voices| voices.iter().all(|voice| voice.events.is_empty()))
                };
                moments.retain(|&(bar, _)| !empty(bar));
                moments
            }
        };

        let meets = line.keeps_length();
        let other = barred(line.tips[1 - end as usize].moment, &lengths);
        let mut stops: BTreeSet<Moment> = candidates
            .into_iter()
            .filter(|&moment| {
                let at = barred(moment, &lengths);
                match end {
                    GripEnd::From => {
                        (at < other || !meets && at == other)
                            && limits.lo.is_none_or(|lo| at > lo || meets && at == lo)
                    }
                    GripEnd::To => {
                        (at > other || !meets && at == other)
                            && limits.hi.is_none_or(|hi| at < hi || meets && at == hi)
                    }
                }
            })
            .collect();
        // So that an end can be let go where it was taken up.
        stops.insert(tip.moment);
        stops
    }

    /// Where the two ends stand once `end` is dropped at `moment`, one of its
    /// stops. An octave line goes on over ties, as when it is drawn, and `None`
    /// where that takes it onto the next one.
    fn dropped(
        &self,
        line: &Gripped,
        end: GripEnd,
        moment: Moment,
        limits: &Limits,
    ) -> Option<[Moment; 2]> {
        let mut ends = line.tips.map(|tip| tip.moment);
        if ends[end as usize] == moment {
            return Some(ends);
        }
        ends[end as usize] = moment;
        if matches!(line.shape, Shape::Octave(_)) {
            let part = &self.score.parts[line.part];
            let notes = note_moments(&timed(&part.staves[line.tips[0].staff]));
            let (from, to) = over_ties(&part.spanners, &notes, (ends[0], ends[1]));
            if limits.lo.is_some_and(|lo| from <= lo) || limits.hi.is_some_and(|hi| to >= hi) {
                return None;
            }
            ends = [from, to];
        }
        Some(ends)
    }

    /// Where the end would go with the pointer at `point`: the stop nearest by
    /// x in the system under the pointer, or else the nearest system of the
    /// page, always on the line's own staff. Close to where it was taken it
    /// stays where it is. `None` where the page has nowhere for it.
    pub fn line_stop(&self, grip: &LineGrip, page: usize, point: Point) -> Option<LineStop> {
        let line = self.gripped(grip.line)?;
        let tip = line.tips[grip.end as usize];
        if (point.x - grip.at.x).hypot(point.y - grip.at.y) < GRIP_SLIP {
            let staff = &self.score.parts[line.part].staves[tip.staff];
            let drawn = self.line_drawn(&line, tip.staff, tip.moment)?;
            return (drawn.page == page).then_some(LineStop {
                measure: staff.measures[tip.moment.0].id,
                onset: tip.moment.1,
                drawn,
            });
        }
        let limits = self.limits(&line);
        let stops = self.end_stops(&line, grip.end, &limits);

        // Every system, with the first bar it draws.
        let systems: Vec<_> = self
            .layout
            .pages
            .iter()
            .enumerate()
            .flat_map(|(page, held)| held.systems.iter().map(move |system| (page, system)))
            .filter_map(|(page, system)| {
                Some((page, system, system.staves.first()?.measures.first()?.index))
            })
            .collect();
        // Those of this page that draw the staff, the nearest first, with the
        // bars each holds.
        let mut near: Vec<(f32, std::ops::Range<usize>, f32)> = systems
            .iter()
            .enumerate()
            .filter(|(_, (on, ..))| *on == page)
            .filter_map(|(at, &(_, system, first))| {
                let staff = system
                    .staves
                    .iter()
                    .find(|staff| (staff.part, staff.staff) == (line.part, tip.staff))?;
                let top = system.staves.first()?.top;
                let bottom = system.staves.last()?.top + (STAFF_LINES - 1) as f32;
                let away = (top - point.y).max(point.y - bottom).max(0.0);
                let end = systems.get(at + 1).map_or(usize::MAX, |&(.., first)| first);
                Some((away, first..end, staff.top))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));

        for (_, bars, top) in near {
            let first = (bars.start, Beats::default());
            let past = (bars.end, Beats::default());
            let mut here: Vec<(f32, Moment)> = stops
                .range(first..past)
                .filter_map(|&moment| {
                    let drawn = self.line_drawn(&line, tip.staff, moment)?;
                    (drawn.page == page && drawn.top == top)
                        .then_some(((drawn.x - point.x).abs(), moment))
                })
                .collect();
            here.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, moment) in here {
                let Some(ends) = self.dropped(&line, grip.end, moment, &limits) else {
                    continue;
                };
                let moment = ends[grip.end as usize];
                let staff = &self.score.parts[line.part].staves[tip.staff];
                return Some(LineStop {
                    measure: staff.measures.get(moment.0)?.id,
                    onset: moment.1,
                    drawn: self.line_drawn(&line, tip.staff, moment)?,
                });
            }
        }
        None
    }

    fn line_drawn(
        &self,
        line: &Gripped,
        staff: usize,
        (measure, onset): Moment,
    ) -> Option<CaretLine> {
        self.caret_line(&Caret {
            part: line.part,
            staff,
            measure,
            onset,
        })
    }

    /// Moves the end to the stop. A slur or a line over chords stays the same
    /// spanner, and an octave line leaves every note where it stands on the
    /// page. A hairpin or pedal hangs on the events at its new moment.
    ///
    /// `None` where the end stays where it was, or cannot go there.
    pub fn line_move(&self, grip: &LineGrip, stop: &LineStop) -> Option<LineMove> {
        let line = self.gripped(grip.line)?;
        let at = grip.end as usize;
        let tip = line.tips[at];
        let staff = &self.score.parts[line.part].staves[tip.staff];
        let bar = staff
            .measures
            .iter()
            .position(|measure| measure.id == stop.measure)?;
        let moment = (bar, stop.onset);
        let limits = self.limits(&line);
        if !self.end_stops(&line, grip.end, &limits).contains(&moment) {
            return None;
        }
        let ends = self.dropped(&line, grip.end, moment, &limits)?;
        if ends == line.tips.map(|tip| tip.moment) {
            return None;
        }

        let (commands, name) = match &line.shape {
            Shape::Hairpin(wedge) => {
                let (rewritten, name) =
                    self.hairpin_moved(line.part, tip.staff, wedge, grip.end, moment)?;
                (marks::set_directions(rewritten).collect(), name)
            }
            Shape::Pedal(pedal) => {
                let (rewritten, name) =
                    self.pedal_moved(line.part, tip.staff, pedal, grip.end, moment)?;
                (marks::set_directions(rewritten).collect(), name)
            }
            &Shape::Slur(own) => {
                let chord = timed(staff)
                    .iter()
                    .find(|timed| timed.voice == tip.voice && timed.moment == moment)?
                    .chord
                    .id;
                let mut spanner = own;
                match grip.end {
                    GripEnd::From => spanner.from = chord,
                    GripEnd::To => spanner.to = chord,
                }
                let commands = vec![
                    Command::RemoveSpanner { id: own.id },
                    Command::AddSpanner { spanner },
                ];
                (commands, line.names[0])
            }
            &(Shape::Octave(own) | Shape::Trill(own)) => {
                let trill = matches!(line.shape, Shape::Trill(_));
                let mut chords = timed(staff);
                chords.retain(|timed| !trill || timed.voice == tip.voice);
                let (from, to) = end_chords(&chords, ends[0], ends[1], |timed| {
                    let own = [own.from, own.to].contains(&timed.chord.id);
                    (!own, timed.voice)
                })?;
                let spanner = Spanner { from, to, ..own };
                let commands = if trill {
                    let mut commands = vec![
                        Command::RemoveSpanner { id: own.id },
                        Command::AddSpanner { spanner },
                    ];
                    // The `tr` the line starts at goes where the start goes.
                    let sign = match self.event_of(own.from) {
                        Some(Event::Chord(chord)) => chord.ornament,
                        _ => None,
                    };
                    if from != own.from
                        && let Some(sign) = sign.filter(|sign| sign.kind == OrnamentKind::Trill)
                    {
                        commands.push(Command::SetOrnament {
                            chord: own.from,
                            ornament: None,
                        });
                        commands.push(Command::SetOrnament {
                            chord: from,
                            ornament: Some(sign),
                        });
                    }
                    commands
                } else {
                    let had = self.octave_lines(line.part, &moments(&chords));
                    let lines: Vec<Spanner> = had
                        .into_iter()
                        .map(|held| if held.id == own.id { spanner } else { held })
                        .collect();
                    self.with_octave_lines(line.part, tip.staff, &lines)
                };
                (commands, line.names[0])
            }
        };
        Some(LineMove {
            commands,
            line: name,
        })
    }

    /// `pedal` with `end` hung at `moment`, and what its ink is named by
    /// afterwards. Retakes left outside it come off. `None` where no voice of
    /// that bar lets it pair.
    fn pedal_moved(
        &self,
        part: usize,
        staff: usize,
        pedal: &[PedalMark],
        end: GripEnd,
        moment: Moment,
    ) -> Option<(Rewritten, Source)> {
        let held = &self.score.parts[part].staves[staff];
        let sung = self.is_sung(part, staff);
        let lengths = bar_lengths(held);
        let (down, up) = (pedal[0], *pedal.last()?);
        let below = down.below;
        let down_moves = end == GripEnd::From;
        let (from, to) = if down_moves {
            (moment, up.moment)
        } else {
            (down.moment, moment)
        };
        let kept = if down_moves { up } else { down };
        let (start, stop) = (barred(from, &lengths), barred(to, &lengths));
        let moves = |mark: &&PedalMark| match mark.kind {
            DirectionKind::PedalDown { .. } => down_moves,
            DirectionKind::PedalUp => !down_moves,
            _ => false,
        };
        let cut = |mark: &&PedalMark| {
            *mark.kind == DirectionKind::PedalChange && !(start < mark.at && mark.at < stop)
        };
        let gone: HashSet<(Id, usize)> = pedal
            .iter()
            .filter(|mark| moves(mark) || cut(mark))
            .map(|mark| (mark.event, mark.index))
            .collect();

        // What the pedals of the staff are to be, however they are written.
        let tag = |kind: &DirectionKind| match kind {
            DirectionKind::PedalDown { line: false } => 0,
            DirectionKind::PedalDown { line: true } => 1,
            DirectionKind::PedalChange => 2,
            _ => 3,
        };
        let shape = |pedal: &[PedalMark]| -> (bool, Vec<(Moment, u8)>) {
            let marks = pedal.iter().map(|mark| (mark.moment, tag(mark.kind)));
            (pedal[0].below, marks.collect())
        };
        let mut wanted: Vec<_> = staff_pedals(held, sung)
            .iter()
            .map(|other| {
                if (other[0].event, other[0].index) != (down.event, down.index) {
                    return shape(other);
                }
                let marks = other
                    .iter()
                    .filter(|mark| !cut(mark))
                    .map(|mark| {
                        let at = if moves(&mark) { moment } else { mark.moment };
                        (at, tag(mark.kind))
                    })
                    .collect();
                (below, marks)
            })
            .collect();
        wanted.sort();

        let (events, _) = self.sounding(part, staff, moment.0)?;
        // In the bar of the other end, both must be in its voice to stay in
        // order.
        let voices: Vec<u8> = if moment.0 == kept.moment.0 {
            vec![kept.voice]
        } else {
            let marks = pedal_marks(held, sung);
            let mut others: Vec<u8> = events.iter().map(|sounding| sounding.voice).collect();
            others.sort_unstable();
            voice_among(&marks, moment, below, &gone)
                .into_iter()
                .chain([kept.voice])
                .chain(others)
                .collect()
        };
        for voice in voices {
            let in_voice: Vec<Sounding> = events
                .iter()
                .filter(|sounding| sounding.voice == voice)
                .copied()
                .collect();
            let Some(&on) = host(&in_voice, moment.1) else {
                continue;
            };

            let mut rewritten = Rewritten::new();
            for mark in pedal.iter().filter(cut) {
                self.slots(&mut rewritten, mark.event)[mark.index] = None;
            }
            // All taken before any is put back, which moves the places after it.
            let moved: Vec<Direction> = pedal
                .iter()
                .filter(moves)
                .filter_map(|mark| self.slots(&mut rewritten, mark.event)[mark.index].take())
                .collect();
            for mut direction in moved {
                direction.offset = moment.1 - on.onset;
                // The nudge belonged to where it was.
                direction.shift = 0;
                let slots = self.slots(&mut rewritten, on.event.id());
                put_pedal(slots, on.onset, direction, sung);
            }

            let after = rewritten_staff(held, &rewritten);
            let pedals = staff_pedals(&after, sung);
            let mut got: Vec<_> = pedals.iter().map(|pedal| shape(pedal)).collect();
            got.sort();
            if got != wanted {
                continue;
            }
            let first = pedals
                .iter()
                .map(|pedal| pedal[0])
                .find(|first| first.below == below && first.moment == from)?;
            let name = Source::attached(first.event, Attached::Direction, first.index);
            return Some((rewritten, name));
        }
        None
    }
}
