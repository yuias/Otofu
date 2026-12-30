//! Frames, entries and their notes: the music of each layer.

use std::collections::HashMap;

use otofu_model::{
    Accidental, BeamAction, Beats, Chord, Duration, Event, Grace, Key, Note, NotePlacement,
    NoteValue, NoteheadShape, Pitch, Placement, QuarterForm, Rest, Score, StemDirection, Step,
    TimeSignature, TupletBracket, TupletNumber, TupletRatio, TupletStyle, Voice,
};

use crate::drums::general_midi_key;
use crate::enigma::{Element, Enigma};
use crate::score::{Spelling, StaffMap};

/// Where an entry's event lives in the model.
#[derive(Debug)]
pub(crate) struct EntryAddr {
    pub(crate) part: usize,
    pub(crate) staff: usize,
    pub(crate) measure: usize,
    /// An index into the measure's voices, not the voice's number.
    pub(crate) voice: usize,
    pub(crate) event: usize,
    /// Finale's id of each note, in the chord's note order. Ties and marks
    /// name a note by this id.
    pub(crate) note_ids: Vec<i32>,
}

/// Entry number -> the event it became. An entry that became no event of its
/// own (a grace, or one of a second voice) is not in it.
#[derive(Debug, Default)]
pub(crate) struct EntryMap {
    pub(crate) entries: HashMap<i32, EntryAddr>,
}

/// An entry's length in EDU (1024 to the quarter) as a duration.
///
/// The highest set bit is the note value and each further bit just below it
/// is a dot. Any other length has no spelling and is kept exact. `dura` is
/// positive.
fn duration_of(dura: i32) -> Duration {
    let bits = dura.count_ones();
    let top = 31u32.saturating_sub(dura.leading_zeros());
    // The 256th note, 16 EDU, is the shortest value; a maxima is 32768.
    let spelled =
        (4..=15).contains(&top) && top + 1 >= bits && dura == ((1 << bits) - 1) << (top + 1 - bits);
    if spelled {
        Duration::dotted(NoteValue::ALL[(15 - top) as usize], (bits - 1) as u8)
    } else {
        Duration::Exact(Beats::new(i64::from(dura), 4096))
    }
}

/// An entry's notes, lowest first, with Finale's id for each.
fn notes_of(entry: &Element, spelling: Spelling, hidden: bool) -> (Vec<i32>, Vec<Note>) {
    let key = Key::Fifths(spelling.fifths);
    let mut note_ids = Vec::new();
    let mut notes = Vec::new();
    for note in entry.children_named("note") {
        // Degrees count from the tonic, which Finale places in the octave of
        // middle C.
        let position = spelling.tonic + note.small("harmLev").unwrap_or(0);
        let step = Step::from_diatonic_index(position);
        // A Finale key alters by whole semitones, so halving drops nothing.
        let alter =
            note.small("harmAlt").unwrap_or(0) + i32::from(key.alteration_quarters(step) / 2);
        let pitch = Pitch::new(step, alter as i8, (4 + position.div_euclid(7)) as i8);
        let mut written = Note::new(pitch);
        written.visible = !hidden;
        // The printed accidental is stored, never worked out.
        if note.flag("showAcci") {
            written.accidental =
                Accidental::of_quarters(pitch.alter_quarters, QuarterForm::default());
            written.accidental_parentheses = note.flag("parenAcci");
        }
        note_ids.push(note_id(note));
        notes.push(written);
    }
    (note_ids, notes)
}

/// Finale's percussion maps and which of their instruments each note plays.
struct Drums<'a> {
    /// (map, note type) -> the place and heads the map gives it.
    maps: HashMap<(i32, i32), &'a Element>,
    /// (entry, note id) -> note type.
    codes: HashMap<(i32, i32), i32>,
}

impl<'a> Drums<'a> {
    fn new(enigma: &'a Enigma) -> Self {
        Self {
            maps: enigma
                .others_of("percussionNoteInfo")
                .filter_map(|(&(map, _), info)| Some(((map, info.small("percNoteType")?), info)))
                .collect(),
            codes: enigma
                .details_of("percussionNoteCode")
                .filter_map(|(&(entry, _, _), code)| {
                    Some(((entry, code.small("noteID")?), code.small("noteCode")?))
                })
                .collect(),
        }
    }

    /// The notes of an entry on a staff that reads by the percussion map
    /// `map`, in the file's order, with Finale's id for each.
    ///
    /// The map decides where a note is drawn and with what head. The degree
    /// stored in the note is the key Finale plays on the instrument the file was
    /// made for, which need not be General MIDI's; it stands in only where the
    /// note's type says nothing, for the place or for the sound. No accidental
    /// is read: one would be about that key, not about anything printed.
    fn notes_of(
        &self,
        map: i32,
        entry_number: i32,
        entry: &Element,
        dura: i32,
        hidden: bool,
    ) -> (Vec<i32>, Vec<Note>) {
        // The map has a head for each of four kinds of value.
        let head_field = match dura {
            8192.. => "dwholeNotehead",
            4096.. => "wholeNotehead",
            2048.. => "halfNotehead",
            _ => "closedNotehead",
        };
        entry
            .children_named("note")
            .map(|note| {
                let id = note_id(note);
                let code = self.codes.get(&(entry_number, id)).copied();
                let info = code.and_then(|code| self.maps.get(&(map, code)));
                // Both count staff positions from middle C on a treble staff,
                // which is how an unpitched note keeps its place.
                let position = info.copied().unwrap_or(note).small("harmLev").unwrap_or(0);
                let mut written = Note::placed(NotePlacement::Unpitched {
                    display: Some((
                        Step::from_diatonic_index(position),
                        (4 + position.div_euclid(7)) as i8,
                    )),
                    sound: code.and_then(general_midi_key).or_else(|| stored_key(note)),
                });
                written.head = info
                    .and_then(|info| info.small(head_field))
                    .map_or(NoteheadShape::Normal, drum_head);
                written.visible = !hidden;
                (id, written)
            })
            .unzip()
    }
}

/// The MIDI key stored in a percussion note: its degree and alteration in C.
fn stored_key(note: &Element) -> Option<u8> {
    let degree = note.small("harmLev").unwrap_or(0);
    let alter = note.small("harmAlt").unwrap_or(0);
    let natural = [0, 2, 4, 5, 7, 9, 11][degree.rem_euclid(7) as usize];
    u8::try_from(60 + 12 * degree.div_euclid(7) + natural + alter)
        .ok()
        .filter(|key| *key <= 127)
}

/// The shape of a character of a percussion notehead font: Maestro Percussion,
/// Broadway Copyist Perc and JazzPerc share one layout, and the fonts of
/// Finale 27 use SMuFL's code points, which no local file does. A
/// character with no shape in the model is drawn as a normal head.
fn drum_head(character: i32) -> NoteheadShape {
    match character {
        120..=122 | 0xE0A6..=0xE0AB => NoteheadShape::X,
        88..=90 | 0xE0B0..=0xE0B3 => NoteheadShape::CircleX,
        35 | 51 | 84 | 116 | 0xE0D7..=0xE0E3 => NoteheadShape::Diamond,
        33 | 49 | 0xE0BA..=0xE0BE => NoteheadShape::Triangle,
        43 | 0xE0AC..=0xE0AF => NoteheadShape::Cross,
        47 | 63 | 85 | 0xE100..=0xE103 => NoteheadShape::Slash,
        41 | 48 | 54 | 94 | 0xE0B8 | 0xE0B9 => NoteheadShape::Square,
        _ => NoteheadShape::Normal,
    }
}

/// Finale's id of a note, which is an attribute of `<note>`, not a child.
fn note_id(note: &Element) -> i32 {
    note.attr("id")
        .and_then(|id| id.trim().parse().ok())
        .unwrap_or(0)
}

/// An entry's event with what the rhythm passes need to know about it.
struct Item {
    /// The entry it came from; the pickup spacer has none.
    entry: Option<i32>,
    event: Event,
    note_ids: Vec<i32>,
    /// The entry's written length in EDU, which is not the time it takes
    /// inside a tuplet.
    dura: i32,
    /// Finale starts a new beam group here.
    beam: bool,
    /// Finale draws level a beam that starts here.
    flat: bool,
    hidden: bool,
}

/// Scales the events of each tuplet by its ratio and marks where it opens and
/// closes. A tuplet whose written lengths never add up to its span, or whose
/// numbers do not make a ratio, is left out: its events keep their written
/// time.
fn tuplets(items: &mut [Item], defs: &HashMap<i32, Vec<&Element>>) {
    for first in 0..items.len() {
        for def in items[first]
            .entry
            .and_then(|entry| defs.get(&entry))
            .into_iter()
            .flatten()
        {
            let [
                Some(symbolic_num),
                Some(symbolic_dur),
                Some(ref_num),
                Some(ref_dur),
            ] = ["symbolicNum", "symbolicDur", "refNum", "refDur"]
                .map(|name| def.small(name).filter(|value| *value > 0).map(i64::from))
            else {
                continue;
            };
            // The span is the written time of `symbolicNum` notes of
            // `symbolicDur`. The ratio puts both sides in their common unit,
            // so that two quarters in the time of three eighths read 4:3 and
            // the time stays exact.
            let span = symbolic_num * symbolic_dur;
            let unit = gcd(symbolic_dur, ref_dur);
            let (Ok(actual), Ok(normal)) = (
                u16::try_from(span / unit),
                u16::try_from(ref_num * ref_dur / unit),
            ) else {
                continue;
            };
            let mut written = 0;
            let Some(last) = (first..items.len()).find(|&index| {
                written += i64::from(items[index].dura);
                written >= span
            }) else {
                continue;
            };
            if written != span {
                continue;
            }

            let hidden = def.flag("hidden");
            let style = TupletStyle {
                // Absent means nothing is shown, as it does in Finale.
                number: if hidden || def.text_of("numStyle").is_none() {
                    TupletNumber::Hidden
                } else {
                    TupletNumber::Actual
                },
                bracket: if hidden || def.text_of("brackStyle").is_none() {
                    TupletBracket::Hidden
                } else if matches!(
                    def.text_of("autoBracketStyle"),
                    Some("neverBeamSide" | "unbeamedOnly")
                ) {
                    TupletBracket::Auto
                } else {
                    TupletBracket::Shown
                },
                placement: match def.text_of("posStyle") {
                    Some("above") => Some(Placement::Above),
                    Some("below") => Some(Placement::Below),
                    _ => None,
                },
            };
            for (index, item) in items.iter_mut().enumerate().take(last + 1).skip(first) {
                let (duration, start, stop, tuplet_style) = match &mut item.event {
                    Event::Chord(chord) => (
                        &mut chord.duration,
                        &mut chord.tuplet_start,
                        &mut chord.tuplet_stop,
                        &mut chord.tuplet_style,
                    ),
                    Event::Rest(rest) => (
                        &mut rest.duration,
                        &mut rest.tuplet_start,
                        &mut rest.tuplet_stop,
                        &mut rest.tuplet_style,
                    ),
                };
                // Inside another tuplet the ratios multiply.
                let ratio = match duration.tuplet() {
                    Some(inner) => TupletRatio::new(
                        inner.actual.saturating_mul(actual),
                        inner.normal.saturating_mul(normal),
                    ),
                    None => TupletRatio::new(actual, normal),
                };
                *duration = duration.with_tuplet(ratio);
                if index == first {
                    // Two tuplets opening on one entry: the first one's style stands.
                    if !*start {
                        *tuplet_style = style;
                    }
                    *start = true;
                }
                *stop |= index == last;
            }
        }
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The `secBeamBreak` flag of each beam level from the sixteenth's on.
const SECONDARY_BREAKS: [&str; 9] = [
    "do16th", "do32nd", "do64th", "do128th", "do256th", "do512th", "do1024th", "do2048th",
    "do4096th",
];

/// Gives the chords of each beam group their beams, level by level. Chords
/// outside a group of two or more keep none.
fn beams(items: &mut [Item], enigma: &Enigma) {
    // A group runs from an entry Finale flags, or from the first short entry
    // when none is open, to the next flag or the first quarter or longer. It
    // runs across hidden entries, which are not in it and end it only by the
    // flag.
    let through_rests = enigma
        .options
        .child("beamOptions")
        .is_some_and(|options| options.flag("extendSecBeamsOverRests"));
    let mut groups = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.hidden {
            if item.beam {
                groups.push(std::mem::take(&mut open));
            }
            continue;
        }
        if item.dura >= 1024 || item.beam {
            groups.push(std::mem::take(&mut open));
        }
        if item.dura < 1024 {
            open.push(index);
        }
    }
    groups.push(open);

    for group in groups {
        // Rests stay in a group but have no beams to carry. Unless the
        // document says otherwise, only the eighth's beam crosses one.
        let mut after_rest = false;
        let (chords, rested): (Vec<usize>, Vec<bool>) = group
            .into_iter()
            .filter_map(|index| {
                if matches!(items[index].event, Event::Chord(_)) {
                    Some((index, std::mem::take(&mut after_rest)))
                } else {
                    after_rest = true;
                    None
                }
            })
            .unzip();
        if chords.len() < 2 {
            continue;
        }
        // The eighth is level 1, and each halving of the written value adds
        // one.
        let levels: Vec<usize> = chords
            .iter()
            .map(|&index| (10 - (31 - items[index].dura.leading_zeros())) as usize)
            .collect();
        // Only a flag on the chord that starts the beam flattens it in Finale.
        // All chords take it, as Flat Beams marks them, so that the group
        // stays level when edited.
        let flat = items[chords[0]].flat;
        // Bit n is set where the beam of level n breaks before the chord.
        let breaks: Vec<u32> = chords
            .iter()
            .zip(rested)
            .map(|(&index, rested)| {
                let cut = if rested && !through_rests {
                    u32::MAX << 2
                } else {
                    0
                };
                let record = items[index]
                    .entry
                    .and_then(|entry| enigma.detail("secBeamBreak", (entry, 0, 0)));
                SECONDARY_BREAKS
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| record.is_some_and(|record| record.flag(name)))
                    .fold(cut, |mask, (offset, _)| mask | 1 << (offset + 2))
            })
            .collect();
        // Whether chord `k` is joined to the one before it at `level`.
        let joined = |k: usize, level: usize| {
            k > 0 && levels[k - 1] >= level && levels[k] >= level && breaks[k] & (1 << level) == 0
        };
        for (k, &index) in chords.iter().enumerate() {
            let actions = (1..=levels[k])
                .map(|level| {
                    match (
                        joined(k, level),
                        k + 1 < chords.len() && joined(k + 1, level),
                    ) {
                        (true, true) => BeamAction::Continue,
                        (false, true) => BeamAction::Begin,
                        (true, false) => BeamAction::End,
                        (false, false) if k == 0 => BeamAction::ForwardHook,
                        (false, false) => BeamAction::BackwardHook,
                    }
                })
                .collect();
            if let Event::Chord(chord) = &mut items[index].event {
                chord.beams = actions;
                chord.flat_beam = flat;
            }
        }
    }
}

/// The `gfhold` field naming each layer's frame; layer n is voice n.
pub(crate) const LAYER_FRAMES: [&str; 4] = ["frame1", "frame2", "frame3", "frame4"];

/// Reads each staff's layers into the voices of its measures, with their
/// tuplets, beams and graces. A measure with no layer keeps the full-measure
/// rest it started with, hidden on a staff that displays no rests in empty
/// measures.
pub(crate) fn fill(enigma: &Enigma, staff_map: &StaffMap, score: &mut Score) -> EntryMap {
    let mut map = EntryMap::default();
    let slash_flagged = enigma
        .options
        .child("graceNoteOptions")
        .is_some_and(|options| options.flag("slashFlaggedGraceNotes"));
    // `details_of` runs in key order, so a nested tuplet's definitions stay in
    // their `inci` order.
    let mut tuplet_defs: HashMap<i32, Vec<&Element>> = HashMap::new();
    for (&(entry, _, _), def) in enigma.details_of("tupletDef") {
        tuplet_defs.entry(entry).or_default().push(def);
    }
    let drums = Drums::new(enigma);
    for (&staff_number, addr) in &staff_map.staves {
        let blank = enigma
            .other("staffSpec", staff_number, 0)
            .is_some_and(|spec| spec.flag("blankMeasure"));
        let measures = &mut score.parts[addr.part].staves[addr.staff].measures;
        for (measure_index, measure) in measures.iter_mut().enumerate() {
            // Finale draws no rest in an empty measure of such a staff; the
            // rest stays so that the measure keeps its length.
            if blank && let Event::Rest(rest) = &mut measure.voices[0].events[0] {
                rest.visible = false;
            }
            let Some(gfhold) = enigma.detail("gfhold", (staff_number, measure.number as i32, 0))
            else {
                continue;
            };
            let spelling = addr.spelling[measure_index];
            // Only the layers the measure has: one with layer 2 alone has
            // voice 2 alone, unless a bar style needs a first voice.
            let mut voices = Vec::new();
            // Clef changes already given to an event, so that a second layer
            // does not repeat one the first carries.
            let mut placed_clefs: Vec<i32> = Vec::new();
            for (layer, frame_field) in LAYER_FRAMES.iter().enumerate() {
                // A bar style restyles the first voice, so a styled bar with
                // nothing in layer 1 keeps its rest there, or a later layer
                // would be the one in slashes. It goes in before that layer's
                // entries are addressed by their voice.
                if layer == 1 && voices.is_empty() && measure.style.is_some() {
                    voices.push(measure.voices[0].clone());
                }
                let Some(frame) = gfhold.small(frame_field) else {
                    continue;
                };
                let Some(first_record) = enigma.other("frameSpec", frame, 0) else {
                    continue;
                };
                // A legacy pickup keeps its entries in the second record, and
                // the first says how far into the measure they start.
                let (spacer, record) =
                    match first_record.small("startTime").filter(|time| *time > 0) {
                        Some(time) => (time, enigma.other("frameSpec", frame, 1)),
                        None => (0, Some(first_record)),
                    };
                let Some(record) = record else {
                    continue;
                };

                // A layer can turn its stems one way whatever it holds, as
                // drum parts have the fourth do. One that does so only beside
                // other layers points them as the voices' order does anyway.
                let layer_stem = enigma
                    .other("layerAtts", layer as i32, 0)
                    .filter(|atts| atts.flag("freezeLayer") && !atts.flag("floatLayer"))
                    .map_or(StemDirection::Automatic, |atts| {
                        if atts.flag("freezeLayUp") {
                            StemDirection::Up
                        } else {
                            StemDirection::Down
                        }
                    });

                let mut items: Vec<Item> = Vec::new();
                if spacer > 0 {
                    items.push(Item {
                        entry: None,
                        event: Event::Rest(Rest::spacer(duration_of(spacer))),
                        note_ids: Vec::new(),
                        dura: spacer,
                        beam: false,
                        flat: false,
                        hidden: true,
                    });
                }

                // Graces wait for the next chord of the layer, which they
                // ornament; ones with no chord after them in the measure are
                // dropped.
                let mut graces: Vec<Grace> = Vec::new();
                let end = record.small("endEntry");
                let mut number = record.small("startEntry");
                // The chain continues into other frames, so it ends at the
                // frame's last entry; it can hold no more steps than there are
                // entries.
                for _ in 0..enigma.entries.len() {
                    let Some((entry_number, entry)) =
                        number.and_then(|n| Some((n, enigma.entry(n)?)))
                    else {
                        break;
                    };
                    // A second voice is not read, and it is no event of this
                    // layer.
                    if let (Some(dura), false) = (
                        entry.small("dura").filter(|dura| *dura > 0),
                        entry.flag("v2"),
                    ) {
                        let hidden = entry.flag("ignore");
                        let (note_ids, notes) = match addr.drum_map {
                            _ if !entry.flag("isNote") => (Vec::new(), Vec::new()),
                            Some(map) => drums.notes_of(map, entry_number, entry, dura, hidden),
                            None => notes_of(entry, spelling, hidden),
                        };
                        // Finale has no cue flag; a note is a cue when its size is
                        // cut. The notes still sound, as the model keeps.
                        let cue = enigma
                            .detail("entrySize", (entry_number, 0, 0))
                            .and_then(|size| size.small("percent"))
                            .is_some_and(|percent| percent < 100);
                        if entry.flag("graceNote") {
                            // The value is the highest set bit; a grace takes
                            // no dots. A rest has nothing to ornament with.
                            let top = 31 - dura.leading_zeros();
                            if !notes.is_empty() && (4..=15).contains(&top) {
                                graces.push(Grace {
                                    notes,
                                    value: NoteValue::ALL[(15 - top) as usize],
                                    slash: entry.flag("slashGrace"),
                                    ..Grace::single(Pitch::new(Step::C, 0, 4), NoteValue::Eighth)
                                });
                            }
                        } else {
                            let duration = duration_of(dura);
                            let event = if notes.is_empty() {
                                let mut rest = Rest::new(duration);
                                rest.visible = !hidden;
                                rest.cue = cue;
                                Event::Rest(rest)
                            } else {
                                let stem = match (entry.flag("freezeStem"), entry.flag("upStem")) {
                                    (true, true) => StemDirection::Up,
                                    (true, false) => StemDirection::Down,
                                    // Without the freeze the flag is only what
                                    // Finale last chose, not something the user
                                    // asked for.
                                    (false, _) => layer_stem,
                                };
                                // Finale slashes a lone flagged grace, never
                                // one of several.
                                if let [only] = graces.as_mut_slice()
                                    && slash_flagged
                                    && only.value > NoteValue::Quarter
                                {
                                    only.slash = true;
                                }
                                // `single` supplies every default; its
                                // placeholder note is replaced.
                                Event::Chord(Chord {
                                    notes,
                                    stem,
                                    graces: std::mem::take(&mut graces),
                                    cue,
                                    cue_sounds: cue,
                                    ..Chord::single(Pitch::new(Step::C, 0, 4), duration)
                                })
                            };
                            items.push(Item {
                                entry: Some(entry_number),
                                event,
                                note_ids,
                                dura,
                                beam: entry.flag("beam"),
                                flat: entry.flag("flatBeam"),
                                hidden,
                            });
                        }
                    }
                    if Some(entry_number) == end {
                        break;
                    }
                    number = entry.attr("next").and_then(|next| next.trim().parse().ok());
                }

                // A rest alone in its frame that is a whole rest is Finale's
                // full-measure rest, whatever the metre.
                if let [
                    Item {
                        event: Event::Rest(rest),
                        ..
                    },
                ] = items.as_mut_slice()
                    && rest.duration == Duration::new(NoteValue::Whole)
                {
                    rest.duration = Duration::Measure;
                }

                if items.is_empty() {
                    continue;
                }
                tuplets(&mut items, &tuplet_defs);
                beams(&mut items, enigma);
                // A clef change goes on the event that starts at its position.
                // Only a measure-length rest can have the measure's length as
                // its duration, and nothing precedes it, so any metre will do.
                let metre = TimeSignature::new(4, 4);
                let mut onset = Beats::new(0, 1);
                for item in &mut items {
                    for &(position, clef) in &addr.clef_changes[measure_index] {
                        if onset == Beats::new(i64::from(position), 4096)
                            && !placed_clefs.contains(&position)
                        {
                            *item.event.clef_change_mut() = Some(clef);
                            placed_clefs.push(position);
                        }
                    }
                    onset += item.event.whole_notes(&metre);
                }
                let mut voice = Voice::new(layer as u8 + 1);
                for (event_index, item) in items.into_iter().enumerate() {
                    if let Some(entry_number) = item.entry {
                        map.entries.insert(
                            entry_number,
                            EntryAddr {
                                part: addr.part,
                                staff: addr.staff,
                                measure: measure_index,
                                voice: voices.len(),
                                event: event_index,
                                note_ids: item.note_ids,
                            },
                        );
                    }
                    voice.events.push(item.event);
                }
                voices.push(voice);
            }
            if !voices.is_empty() {
                measure.voices = voices;
            }
        }
    }
    map
}
