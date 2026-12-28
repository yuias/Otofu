//! Drawing notes on the staff above or below the one their voice belongs to.

use super::{Located, Rewritten, Session};
use otofu_model::{ClefShape, Command, Event, Id};
use std::collections::BTreeMap;

impl Session {
    /// What drawing the held chords one staff lower takes, or one higher. They
    /// stay in their voice, so its rhythm and beams stay too, and the signs of
    /// both staves are written again. A chord goes no further than the staves
    /// of its part, and not onto a percussion staff or off one, where a line
    /// means something else.
    ///
    /// `None` where no held chord can go.
    pub fn cross_staff(&self, ids: &[Id], down: bool) -> Option<Vec<Command>> {
        let voices = self.crossed(ids, down);
        if voices.is_empty() {
            return None;
        }
        let spanners = self
            .score
            .parts
            .iter()
            .map(|part| part.spanners.clone())
            .collect();
        Some(self.rewrite(&voices, spanners))
    }

    /// Whether [`Session::cross_staff`] would move a chord, for a menu that asks
    /// while it is open: planning the signs reads the whole score.
    pub fn crosses_staff(&self, ids: &[Id], down: bool) -> bool {
        !self.crossed(ids, down).is_empty()
    }

    /// The voices of the held chords with those that can go drawn on the next
    /// staff.
    fn crossed(&self, ids: &[Id], down: bool) -> Vec<Rewritten> {
        let mut voices: BTreeMap<(usize, usize, usize, usize), Rewritten> = BTreeMap::new();
        for id in self.held(ids).chords {
            let Some(Located::Chord(at)) = self.score.locate(id) else {
                continue;
            };
            let staves = &self.score.parts[at.part].staves;
            let on = |shift: i8| {
                at.staff
                    .checked_add_signed(shift.into())
                    .filter(|&staff| staff < staves.len())
            };
            let voice = &staves[at.staff].measures[at.measure].voices[at.voice];
            let Event::Chord(chord) = &voice.events[at.event] else {
                continue;
            };
            // A shift that leaves the part is drawn as none.
            let now = on(chord.staff_shift).map_or(0, |_| chord.staff_shift);
            let shift = now.saturating_add(if down { 1 } else { -1 });
            let Some(target) = on(shift) else {
                continue;
            };
            let drums = |staff: usize| {
                self.in_force(at.part, staff, at.measure)
                    .is_some_and(|force| force.clef.shape == ClefShape::Percussion)
            };
            if drums(target) || drums(at.staff) {
                continue;
            }
            let rewritten = voices
                .entry((at.part, at.staff, at.measure, at.voice))
                .or_insert_with(|| Rewritten {
                    part: at.part,
                    staff: at.staff,
                    measure: at.measure,
                    number: voice.number,
                    events: voice.events.clone(),
                });
            if let Event::Chord(chord) = &mut rewritten.events[at.event] {
                chord.staff_shift = shift;
            }
        }
        voices.into_values().collect()
    }
}
