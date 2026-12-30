//! What goes inside `<notations>`.

use std::collections::{HashMap, HashSet};
use std::mem::discriminant;

use otofu_model::{
    Arpeggio, Articulation, Beats, BreathShape, CaesuraShape, Chord, Event, Fermata, FermataShape,
    Fingering, GlissandoLine, Id, Note, Ornament, OrnamentKind, Part, Placement, Rest,
    RollDirection, SlideLength, Spanner, SpannerKind, TimeSignature, Tremolo, TupletBracket,
    TupletNumber, TupletStyle,
};

use super::{Xml, accidental_name};
use crate::spanner::Place;

/// What one end of a spanner writes. `number` tells spans of one kind that
/// overlap apart; a tie is told apart by its note and carries none.
#[derive(Clone, Copy)]
pub(super) enum Mark {
    Tie {
        placement: Option<Placement>,
    },
    Slur {
        number: u8,
        placement: Option<Placement>,
        dashed: bool,
    },
    Glissando {
        number: u8,
        line: GlissandoLine,
    },
    TrillLine {
        number: u8,
        placement: Option<Placement>,
    },
    OctaveLine {
        number: u8,
        octaves: i8,
        /// From the end of the last chord back to where the line stops.
        stop_offset: Beats,
    },
}

/// One end of a spanner. The placement is written on a start only, which is
/// where the reader takes it from.
#[derive(Clone, Copy)]
pub(super) struct End {
    pub mark: Mark,
    pub starts: bool,
}

/// The ends of a part's spanners, by where they are written.
pub(super) struct Spans(HashMap<Place, Vec<End>>);

impl Spans {
    /// Numbers the part's spanners in the order the reader pairs them in. A
    /// start takes the lowest number of its kind that no open span holds and
    /// that no span closed at the same place held, so a stop and a start that
    /// meet on one chord can never be taken for each other.
    ///
    /// An octave line's marks stand at moments of a staff and belong to no
    /// voice, so its lines are numbered by when they are open instead.
    pub(super) fn of(part: &Part, metres: &[TimeSignature]) -> Self {
        let mut places: HashMap<Id, Place> = HashMap::new();
        // When each chord starts and ends, and when the chords of each
        // measure of a staff start.
        let mut moments: HashMap<Place, (Beats, Beats)> = HashMap::new();
        let mut onsets: HashMap<(usize, usize), Vec<Beats>> = HashMap::new();
        for (staff, held) in part.staves.iter().enumerate() {
            for (measure, (bar, time)) in held.measures.iter().zip(metres).enumerate() {
                for voice in &bar.voices {
                    let mut onset = Beats::from_integer(0);
                    for (event, held) in voice.events.iter().enumerate() {
                        let start = onset;
                        onset += held.whole_notes(time);
                        let Event::Chord(chord) = held else { continue };
                        let at = |grace, note| Place {
                            measure,
                            staff,
                            voice: voice.number,
                            event,
                            grace,
                            note,
                        };
                        places.insert(chord.id, at(None, None));
                        moments.insert(at(None, None), (start, onset));
                        onsets.entry((measure, staff)).or_default().push(start);
                        for (index, note) in chord.notes.iter().enumerate() {
                            places.insert(note.id, at(None, Some(index)));
                        }
                        for (grace, ornament) in chord.graces.iter().enumerate() {
                            for (index, note) in ornament.notes.iter().enumerate() {
                                places.insert(note.id, at(Some(grace), Some(index)));
                            }
                        }
                    }
                }
            }
        }

        // `(place, starts, spanner)`. The sort is stable, so a span that opens
        // and closes on one place keeps its start first.
        let mut ends = Vec::new();
        // The moments an octave line starts and stops at, with its chords.
        let mut lines = Vec::new();
        let mut stop_offsets = vec![Beats::from_integer(0); part.spanners.len()];
        for (index, spanner) in part.spanners.iter().enumerate() {
            let Spanner {
                id: _,
                kind,
                from,
                to,
                placement: _,
                dashed: _,
            } = spanner;
            let (Some(&(mut from)), Some(&(mut to))) = (places.get(from), places.get(to)) else {
                continue;
            };
            if matches!(kind, SpannerKind::OctaveLine { .. })
                && moments.contains_key(&from)
                && moments.contains_key(&to)
            {
                // A line may name its later chord first; its start has to be
                // written at the earlier one.
                if (to.measure, moments[&to].0) < (from.measure, moments[&from].0) {
                    std::mem::swap(&mut from, &mut to);
                }
                let (onset, end) = moments[&to];
                // The line covers what starts before its stop, so it stops
                // before the next chord of the staff, which another voice may
                // start while the last one is still sounding.
                let stop = onsets[&(to.measure, to.staff)]
                    .iter()
                    .copied()
                    .filter(|&next| next > onset && next < end)
                    .min()
                    .unwrap_or(end);
                stop_offsets[index] = stop - end;
                let start = (from.measure, moments[&from].0);
                lines.push((start, from, (to.measure, stop), to, index));
            }
            ends.push((from, true, index));
            ends.push((to, false, index));
        }
        ends.sort_by_key(|(place, ..)| *place);

        // A tie is numbered with the rest and the number dropped when it is
        // written, which keeps this loop free of special cases.
        let class = |index: usize| discriminant(&part.spanners[index].kind);
        let mut numbers = vec![0u8; part.spanners.len()];
        let mut started = vec![false; part.spanners.len()];
        let mut closed = vec![false; part.spanners.len()];
        let mut open = HashSet::new();
        for group in ends.chunk_by(|a, b| a.0 == b.0) {
            let mut freed = Vec::new();
            for &(_, starts, index) in group {
                if !starts && started[index] {
                    open.remove(&(class(index), numbers[index]));
                    freed.push((class(index), numbers[index]));
                    closed[index] = true;
                }
            }
            for &(_, starts, index) in group {
                if starts {
                    let number = (1..)
                        .find(|number| {
                            let key = (class(index), *number);
                            !open.contains(&key) && !freed.contains(&key)
                        })
                        .expect("an unbounded range has an unused number");
                    numbers[index] = number;
                    started[index] = true;
                    open.insert((class(index), number));
                }
            }
            for &(_, starts, index) in group {
                if !starts && !closed[index] {
                    open.remove(&(class(index), numbers[index]));
                }
            }
        }

        // A number is free once its line has stopped, unless that stop is
        // written after the new start: a reader going through the file would
        // meet the two starts first.
        lines.sort_by_key(|&(start, from, ..)| (start, from));
        let mut latest: Vec<((usize, Beats), Place)> = Vec::new();
        for (start, from, stop, to, index) in lines {
            let slot = latest
                .iter()
                .position(|&(stopped, last)| {
                    stopped <= start && (last.staff != from.staff || last < from)
                })
                .unwrap_or(latest.len());
            if slot == latest.len() {
                latest.push((stop, to));
            } else {
                latest[slot] = (stop, to);
            }
            numbers[index] = u8::try_from(slot + 1).expect("few lines are open at once");
        }

        let mut spans: HashMap<Place, Vec<End>> = HashMap::new();
        for (place, starts, index) in ends {
            let Spanner {
                id: _,
                kind,
                from: _,
                to: _,
                placement,
                dashed,
            } = &part.spanners[index];
            let number = numbers[index];
            let mark = match kind {
                SpannerKind::Tie => Mark::Tie {
                    placement: *placement,
                },
                SpannerKind::Slur => Mark::Slur {
                    number,
                    placement: *placement,
                    dashed: *dashed,
                },
                SpannerKind::OctaveLine { octaves } => Mark::OctaveLine {
                    number,
                    octaves: *octaves,
                    stop_offset: stop_offsets[index],
                },
                SpannerKind::TrillLine => Mark::TrillLine {
                    number,
                    placement: *placement,
                },
                SpannerKind::Glissando { line } => Mark::Glissando {
                    number,
                    line: *line,
                },
            };
            spans.entry(place).or_default().push(End { mark, starts });
        }
        Self(spans)
    }

    pub(super) fn at(&self, place: Place) -> &[End] {
        self.0.get(&place).map_or(&[], Vec::as_slice)
    }
}

/// The ties and glissandi that end on one note.
fn note_marks(xml: &mut Xml, ends: &[End]) {
    for end in ends {
        let kind = if end.starts { "start" } else { "stop" };
        match end.mark {
            Mark::Tie { placement } => {
                let mut attributes = vec![("type", kind)];
                if let Some(placement) = placement.filter(|_| end.starts) {
                    attributes.push(("placement", placement_name(placement)));
                }
                xml.empty("tied", &attributes);
            }
            Mark::Glissando { number, line } => {
                let number = number.to_string();
                let mut attributes = vec![("type", kind), ("number", &number)];
                // The reader takes an absent type by element, so it is stated.
                if end.starts {
                    attributes.push((
                        "line-type",
                        match line {
                            GlissandoLine::Straight => "solid",
                            GlissandoLine::Wavy => "wavy",
                            GlissandoLine::Dashed => "dashed",
                            GlissandoLine::Dotted => "dotted",
                        },
                    ));
                }
                xml.empty("glissando", &attributes);
            }
            Mark::Slur { .. } | Mark::TrillLine { .. } | Mark::OctaveLine { .. } => {}
        }
    }
}

/// The slurs and trill lines that end on a chord. A trill line with no
/// placement of its own takes that of a `<trill-mark>` in its group, so each
/// line is a group of its own.
fn chord_marks(xml: &mut Xml, ends: &[End]) {
    for end in ends {
        let kind = if end.starts { "start" } else { "stop" };
        match end.mark {
            Mark::Slur {
                number,
                placement,
                dashed,
            } => {
                let number = number.to_string();
                let mut attributes = vec![("type", kind), ("number", &number)];
                if let Some(placement) = placement.filter(|_| end.starts) {
                    attributes.push(("placement", placement_name(placement)));
                }
                if dashed && end.starts {
                    attributes.push(("line-type", "dashed"));
                }
                xml.empty("slur", &attributes);
            }
            Mark::TrillLine { number, placement } => {
                let number = number.to_string();
                let mut attributes = vec![("type", kind), ("number", &number)];
                if let Some(placement) = placement.filter(|_| end.starts) {
                    attributes.push(("placement", placement_name(placement)));
                }
                xml.open("ornaments", &[]);
                xml.empty("wavy-line", &attributes);
                xml.close("ornaments");
            }
            Mark::Tie { .. } | Mark::Glissando { .. } | Mark::OctaveLine { .. } => {}
        }
    }
}

fn placement_name(placement: Placement) -> &'static str {
    match placement {
        Placement::Above => "above",
        Placement::Below => "below",
    }
}

/// The marks of one head of a chord. The reader takes the chord's marks from
/// its first head, so those are written there alone; an arpeggio is a mark on
/// each note that takes part in it, and a fingering belongs to its own note.
/// `tremolo_stop` is the stroke count of the chord that opened a two-chord
/// tremolo, when this chord closes it. `note_ends` are the ties and glissandi
/// of this head, and `chord_ends` the slurs and trill lines of the chord.
pub(super) fn chord(
    xml: &mut Xml,
    chord: &Chord,
    note: &Note,
    head: usize,
    tremolo_stop: Option<u8>,
    note_ends: &[End],
    chord_ends: &[End],
) {
    let first = head == 0;
    let tremolo = match (tremolo_stop, chord.tremolo) {
        (Some(strokes), _) => Some(("stop", strokes)),
        (
            None,
            Some(Tremolo {
                strokes,
                alternates_with_next,
            }),
        ) => {
            let kind = if alternates_with_next {
                "start"
            } else {
                "single"
            };
            Some((kind, strokes))
        }
        (None, None) => None,
    };
    // Slurs and trill lines hang on the chord, so the reader takes them from
    // its first head, like the marks above.
    let chord_ends = if first { chord_ends } else { &[] };
    let marked = chord.tuplet_start
        || chord.tuplet_stop
        || !chord.articulations.is_empty()
        || chord.fermata.is_some()
        || chord.ornament.is_some()
        || tremolo.is_some()
        || chord_ends
            .iter()
            .any(|end| matches!(end.mark, Mark::Slur { .. } | Mark::TrillLine { .. }));
    if !(first && marked)
        && chord.arpeggio.is_none()
        && note.fingering.is_none()
        && note_ends.is_empty()
    {
        return;
    }
    xml.open("notations", &[]);
    if first {
        tuplet(
            xml,
            chord.tuplet_start,
            chord.tuplet_stop,
            &chord.tuplet_style,
        );
        articulations(xml, &chord.articulations);
        if let Some(fermata) = &chord.fermata {
            self::fermata(xml, fermata);
        }
        if chord.ornament.is_some() || tremolo.is_some() {
            xml.open("ornaments", &[]);
            if let Some(ornament) = &chord.ornament {
                self::ornament(xml, ornament);
            }
            if let Some((kind, strokes)) = tremolo {
                // The schema wants the count, and the reader takes a missing
                // one as three, so it is always written, the stop included.
                xml.text("tremolo", &[("type", kind)], &strokes.to_string());
            }
            xml.close("ornaments");
        }
    }
    if let Some(arpeggio) = chord.arpeggio {
        let heads = chord.notes.len();
        match arpeggio {
            Arpeggio::Rolled { direction } => {
                let attributes: &[(&str, &str)] = match direction {
                    None => &[],
                    Some(RollDirection::Up) => &[("direction", "up")],
                    Some(RollDirection::Down) => &[("direction", "down")],
                };
                xml.empty("arpeggiate", attributes);
            }
            // The schema asks which end of the bracket the note sits at.
            Arpeggio::Together => {
                let end = if head > 0 && head + 1 == heads {
                    "top"
                } else {
                    "bottom"
                };
                xml.empty("non-arpeggiate", &[("type", end)]);
            }
        }
    }
    fingering(xml, note);
    note_marks(xml, note_ends);
    chord_marks(xml, chord_ends);
    xml.close("notations");
}

/// A rest carries a fermata and the end of a tuplet, and nothing else.
pub(super) fn rest(xml: &mut Xml, rest: &Rest) {
    if !(rest.tuplet_start || rest.tuplet_stop || rest.fermata.is_some()) {
        return;
    }
    xml.open("notations", &[]);
    tuplet(xml, rest.tuplet_start, rest.tuplet_stop, &rest.tuplet_style);
    if let Some(fermata) = &rest.fermata {
        self::fermata(xml, fermata);
    }
    xml.close("notations");
}

/// A grace note carries its finger and its ties, as any note does.
pub(super) fn grace(xml: &mut Xml, note: &Note, ends: &[End]) {
    if note.fingering.is_none() && ends.is_empty() {
        return;
    }
    xml.open("notations", &[]);
    note_marks(xml, ends);
    fingering(xml, note);
    xml.close("notations");
}

/// The brackets a tuplet opens or closes on this note. `style` is only
/// written with a start, as the reader reads it only there.
fn tuplet(xml: &mut Xml, start: bool, stop: bool, style: &TupletStyle) {
    let TupletStyle {
        number,
        bracket,
        placement,
    } = style;
    if start {
        let mut attributes = vec![("type", "start")];
        match number {
            TupletNumber::Actual => {}
            TupletNumber::Hidden => attributes.push(("show-number", "none")),
        }
        match bracket {
            TupletBracket::Auto => {}
            TupletBracket::Shown => attributes.push(("bracket", "yes")),
            TupletBracket::Hidden => attributes.push(("bracket", "no")),
        }
        if let Some(placement) = placement {
            attributes.push(("placement", placement_name(*placement)));
        }
        xml.empty("tuplet", &attributes);
    }
    if stop {
        xml.empty("tuplet", &[("type", "stop")]);
    }
}

/// The reader lists the marks in the order of their groups, and a player's
/// sign, such as a bowing, is a `<technical>` where the rest are
/// `<articulations>`. So each run of one sort
/// is a group of its own, and the order the model holds comes back.
fn articulations(xml: &mut Xml, marks: &[Articulation]) {
    for run in marks.chunk_by(|a, b| a.is_technical() == b.is_technical()) {
        let group = if run[0].is_technical() {
            "technical"
        } else {
            "articulations"
        };
        xml.open(group, &[]);
        for mark in run {
            match mark {
                Articulation::Staccato => xml.empty("staccato", &[]),
                Articulation::Staccatissimo => xml.empty("staccatissimo", &[]),
                Articulation::Accent => xml.empty("accent", &[]),
                Articulation::Marcato => xml.empty("strong-accent", &[]),
                Articulation::Tenuto => xml.empty("tenuto", &[]),
                Articulation::BreathMark(shape) => xml.text(
                    "breath-mark",
                    &[],
                    match shape {
                        BreathShape::Comma => "comma",
                        BreathShape::Tick => "tick",
                        BreathShape::UpBow => "upbow",
                        BreathShape::Salzedo => "salzedo",
                    },
                ),
                Articulation::Caesura(shape) => xml.text(
                    "caesura",
                    &[],
                    match shape {
                        CaesuraShape::Normal => "normal",
                        CaesuraShape::Thick => "thick",
                        CaesuraShape::Short => "short",
                        CaesuraShape::Curved => "curved",
                        CaesuraShape::Single => "single",
                    },
                ),
                Articulation::UpBow => xml.empty("up-bow", &[]),
                Articulation::DownBow => xml.empty("down-bow", &[]),
                Articulation::Spiccato => xml.empty("spiccato", &[]),
                Articulation::SoftAccent => xml.empty("soft-accent", &[]),
                Articulation::Stress => xml.empty("stress", &[]),
                Articulation::Unstress => xml.empty("unstress", &[]),
                Articulation::Harmonic => xml.empty("harmonic", &[]),
                Articulation::OpenString => xml.empty("open-string", &[]),
                Articulation::ThumbPosition => xml.empty("thumb-position", &[]),
                Articulation::SnapPizzicato => xml.empty("snap-pizzicato", &[]),
                Articulation::Fingernails => xml.empty("fingernails", &[]),
                Articulation::Stopped => xml.empty("stopped", &[]),
                Articulation::HalfStopped => xml.empty("half-muted", &[]),
                Articulation::Open => xml.empty("open", &[]),
                Articulation::DoubleTongue => xml.empty("double-tongue", &[]),
                Articulation::TripleTongue => xml.empty("triple-tongue", &[]),
                Articulation::Scoop => xml.empty("scoop", &[]),
                Articulation::Plop => xml.empty("plop", &[]),
                Articulation::Doit(length) => {
                    xml.empty("doit", &[("line-length", line_length(*length))]);
                }
                Articulation::Falloff(length) => {
                    xml.empty("falloff", &[("line-length", line_length(*length))]);
                }
            }
        }
        xml.close(group);
    }
}

fn line_length(length: SlideLength) -> &'static str {
    match length {
        SlideLength::Short => "short",
        SlideLength::Medium => "medium",
        SlideLength::Long => "long",
    }
}

/// With no placement the reader reads the fermata as upright, so `None` is
/// written so.
fn fermata(xml: &mut Xml, fermata: &Fermata) {
    let Fermata { shape, placement } = fermata;
    let kind = match placement {
        Some(Placement::Below) => "inverted",
        Some(Placement::Above) | None => "upright",
    };
    let shape = match shape {
        FermataShape::Normal => "normal",
        FermataShape::Short => "angled",
        FermataShape::Long => "square",
        FermataShape::VeryShort => "double-angled",
        FermataShape::VeryLong => "double-square",
    };
    xml.text("fermata", &[("type", kind)], shape);
}

/// An ornament with the accidental marks that go with it. The reader gives a
/// mark to the ornament it directly follows, and puts it above or below by its
/// placement, so each is written with one.
fn ornament(xml: &mut Xml, ornament: &Ornament) {
    let Ornament {
        kind,
        placement,
        accidental_above,
        accidental_below,
    } = ornament;
    let (name, slashed) = match kind {
        OrnamentKind::Trill => ("trill-mark", false),
        OrnamentKind::Mordent => ("mordent", false),
        OrnamentKind::InvertedMordent => ("inverted-mordent", false),
        OrnamentKind::Turn => ("turn", false),
        OrnamentKind::InvertedTurn => ("inverted-turn", false),
        OrnamentKind::DelayedTurn => ("delayed-turn", false),
        OrnamentKind::DelayedInvertedTurn => ("delayed-inverted-turn", false),
        OrnamentKind::SlashedTurn => ("turn", true),
    };
    let mut attributes = Vec::new();
    if let Some(placement) = placement {
        attributes.push(("placement", placement_name(*placement)));
    }
    if slashed {
        attributes.push(("slash", "yes"));
    }
    xml.empty(name, &attributes);
    for (accidental, side) in [(accidental_above, "above"), (accidental_below, "below")] {
        if let Some(accidental) = accidental {
            xml.text(
                "accidental-mark",
                &[("placement", side)],
                accidental_name(*accidental),
            );
        }
    }
}

fn fingering(xml: &mut Xml, note: &Note) {
    let Some(Fingering { text, placement }) = &note.fingering else {
        return;
    };
    let attributes: &[(&str, &str)] = match placement {
        None => &[],
        Some(Placement::Above) => &[("placement", "above")],
        Some(Placement::Below) => &[("placement", "below")],
    };
    xml.open("technical", &[]);
    xml.text("fingering", attributes, text);
    xml.close("technical");
}
