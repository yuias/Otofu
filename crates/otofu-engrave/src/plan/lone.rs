//! One event, or one head of it, composed over a measure that is already on
//! the page: what a preview of an entry draws, and what a screen shows of a
//! hidden note or rest.
//!
//! The marks come from the same functions that engraving a measure calls, so
//! that they cannot be drawn differently. Nothing around them is laid out
//! again: the columns stay where they are, and a stem that a beam would settle
//! is drawn as for a note on its own.

use super::*;

/// The measure an event is composed over.
pub struct Lone<'a> {
    /// The measure with the event in it.
    pub measure: &'a Measure,
    pub time: &'a TimeSignature,
    /// For each event of each voice, the clef it is read in and how many
    /// octaves an octave line displaces it.
    pub readings: &'a [Vec<(Clef, i8)>],
    /// Where the event is, as indices into `measure`.
    pub voice: usize,
    pub event: usize,
    /// The measure as the page draws it now.
    pub drawn: &'a layout::MeasureLayout,
    pub staff_top: f32,
    /// The column the event stands in, before any step aside for another
    /// voice.
    pub x: f32,
    /// Draws a rest where its own voice has it, also where another voice's
    /// equal rest would stand for both.
    pub own_place: bool,
}

impl Lone<'_> {
    fn readings(&self) -> Vec<Vec<Reading>> {
        self.readings
            .iter()
            .map(|voice| {
                voice
                    .iter()
                    .map(|&(clef, octaves)| Reading {
                        clef,
                        staff_top: self.staff_top,
                        octaves,
                        shift: 0,
                    })
                    .collect()
            })
            .collect()
    }

    fn onset(&self) -> Beats {
        self.measure.voices[self.voice].events[..self.event]
            .iter()
            .map(|event| event.whole_notes(self.time))
            .sum()
    }

    /// The whole event: the chord with its stem and flag, or the rest.
    pub fn event_marks(&self, metrics: &Metrics) -> Vec<Mark> {
        match &self.measure.voices[self.voice].events[self.event] {
            Event::Chord(chord) => self.chord_marks(metrics, chord, None),
            Event::Rest(rest) => {
                let mut marks = Vec::new();
                let readings = self.readings();
                let placement = if self.own_place {
                    |metrics, measure, time, readings, voice, onset, rest, staff_top| {
                        Some(voice_rest_placement(
                            metrics, measure, time, readings, voice, onset, rest, staff_top,
                        ))
                    }
                } else {
                    rest_placement
                };
                if let Some(placed) = placement(
                    metrics,
                    self.measure,
                    self.time,
                    &readings,
                    self.voice,
                    self.onset(),
                    rest,
                    self.staff_top,
                ) {
                    let (_, voice_count) = voice_slot(self.measure, self.voice);
                    emit_rest(
                        &mut Marks::of(&mut marks, Source::new(rest.id)),
                        metrics,
                        &placed.rest,
                        self.x,
                        self.staff_top,
                        self.drawn.content_start,
                        self.drawn.music_right,
                        rest_fills_measure(
                            rest,
                            &self.measure.voices[self.voice],
                            voice_count,
                            self.time,
                        ),
                        &readings[self.voice][self.event].clef,
                        placed.voice_shift,
                        &placed.peers,
                        0.0,
                    );
                }
                own(marks)
            }
        }
    }

    /// The head of `note` alone, with its accidental, dots and ledger lines,
    /// as it stands in its chord. `stem_up` is the direction of the chord's
    /// stem where something other than its notes has settled it, as a beam
    /// does.
    pub fn head_marks(&self, metrics: &Metrics, note: Id, stem_up: Option<bool>) -> Vec<Mark> {
        let Event::Chord(chord) = &self.measure.voices[self.voice].events[self.event] else {
            return Vec::new();
        };
        let Some(held) = chord.notes.iter().find(|held| held.id == note) else {
            return Vec::new();
        };
        let (clef, octaves) = self.readings[self.voice][self.event];
        let position = staffpos::note_position(&clef, held) - 7 * i32::from(octaves);
        note_only(
            self.chord_marks(metrics, chord, stem_up),
            note,
            &[position],
            self.staff_top,
        )
    }

    fn chord_marks(&self, metrics: &Metrics, chord: &Chord, stem_up: Option<bool>) -> Vec<Mark> {
        let readings = self.readings();
        let displaced = voice_displacements(self.measure, self.time);
        let accidentals =
            accidental_stacks(self.measure, metrics, self.time, &readings, &displaced);
        let (rank, voice_count) = voice_slot(self.measure, self.voice);
        let shift = displaced[self.voice][self.event];
        let x = self.x + voice_displacement(metrics, chord, shift);
        let onset = self.onset();
        let columns = ColumnLayout {
            columns: &[],
            offsets: &[],
            content_start: self.drawn.content_start,
            right: self.drawn.music_right,
            length: self.drawn.length,
            barline_left: self.drawn.music_right,
        };
        let stem = match stem_up {
            Some(true) => StemDirection::Up,
            Some(false) => StemDirection::Down,
            None => voice_stem(chord.stem, rank, voice_count),
        };
        let mut marks = Vec::new();
        emit_chord(
            &mut Marks::of(&mut marks, Source::new(chord.id)),
            metrics,
            chord,
            readings[self.voice][self.event],
            &ChordPlacement {
                x,
                displacement: voice_clearance(metrics, chord, shift),
                dot_edge: if shift == VoiceShift::Stays {
                    x + moved_edge(metrics, self.measure, self.time, &displaced, onset)
                } else {
                    x
                },
                stem,
                voices: voice_count,
                beam_tip: None,
                tremolo_pair: false,
                accidentals: accidentals.of(self.voice, self.event),
                accidental_step: accidentals.grid(self.voice, self.event).1,
                accidental_inset: accidentals.inset(self.voice, self.event),
                onset,
                next_onset: onset,
                last_in_measure: true,
                lower_staff: false,
                technical_below: false,
                ornament_above: true,
                voice_index: self.voice,
                other_ink: &[],
                graces: &[],
                columns: &columns,
            },
            &mut SpanCollector {
                staff: 0,
                ends: &Ends::default(),
                spans: &mut Spans::default(),
            },
        );
        own(marks)
    }

    /// The grace group `grace` of the chord as a group on its own, standing
    /// where its place in the run puts it, with `right` the left edge of the
    /// ink of the note it leads to. With `note`, that head of it alone.
    pub fn grace_marks(
        &self,
        metrics: &Metrics,
        grace: Id,
        right: f32,
        note: Option<Id>,
    ) -> Vec<Mark> {
        let Event::Chord(chord) = &self.measure.voices[self.voice].events[self.event] else {
            return Vec::new();
        };
        let Some(index) = chord.graces.iter().position(|held| held.id == grace) else {
            return Vec::new();
        };
        let width = |grace: &Grace| metrics.width(grace_head(metrics, grace)) * metrics.grace_scale;
        let step = grace_step(metrics, chord);
        let run = chord.graces.len() - 1;
        let last = chord.graces.last().map_or(0.0, width);
        let later: f32 = chord.graces[index + 1..]
            .iter()
            .map(|grace| grace_signs(metrics, grace).room())
            .sum();
        // What `emit_graces` works out for the whole run.
        let head_x =
            right - GRACE_PRINCIPAL_GAP - last - run as f32 * step + index as f32 * step - later;
        let mut lone = chord.clone();
        lone.graces = vec![chord.graces[index].clone()];
        let (clef, octaves) = self.readings[self.voice][self.event];
        let reading = Reading {
            clef,
            staff_top: self.staff_top,
            octaves,
            shift: 0,
        };
        let mut marks = Vec::new();
        emit_graces(
            &mut Marks::of(&mut marks, Source::new(chord.id)),
            metrics,
            &lone,
            &[reading],
            head_x + GRACE_PRINCIPAL_GAP + width(&lone.graces[0]),
        );
        let marks = own(marks);
        match note {
            Some(note) => {
                let positions: Vec<i32> = lone.graces[0]
                    .notes
                    .iter()
                    .filter(|held| held.id == note)
                    .map(|held| reading.position(held))
                    .collect();
                note_only(marks, note, &positions, self.staff_top)
            }
            None => marks,
        }
    }
}

/// The marks of the note or rest itself: what an entry may carry over from the
/// event it replaces, a fermata for one, is on the page already.
fn own(mut marks: Vec<Mark>) -> Vec<Mark> {
    marks.retain(|mark| {
        matches!(
            mark.role(),
            MarkRole::Notehead
                | MarkRole::Accidental
                | MarkRole::AugmentationDot
                | MarkRole::Stem
                | MarkRole::Flag
                | MarkRole::LedgerLine
                | MarkRole::Rest
        )
    });
    marks
}

/// What belongs to `note` in the marks of its chord: its own, and the ledger
/// lines that reach its `positions`.
fn note_only(mut marks: Vec<Mark>, note: Id, positions: &[i32], staff_top: f32) -> Vec<Mark> {
    let lines: Vec<f32> = positions
        .iter()
        .flat_map(|&position| staffpos::ledger_positions(position))
        .map(|line| staff_top + staffpos::offset(line))
        .collect();
    marks.retain(|mark| match &mark.kind {
        MarkKind::Line(line) if line.role == MarkRole::LedgerLine => lines.contains(&line.from.y),
        _ => mark.source == Some(Source::new(note)),
    });
    marks
}
