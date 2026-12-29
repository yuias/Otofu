//! What a score sounds like, without any audio.
//!
//! The crate depends on the model only, so a front end of any kind can use it.

mod dynamics;
mod notes;
mod order;
mod pedal;
mod sounds;
mod tempo;

use otofu_model::{Beats, Id, Score};

pub use notes::sound_of;
use order::ticks;
pub use order::{bar_lengths, played_order};
pub use otofu_model::instrument::name_words;
pub use sounds::{PartSound, Seat, drum_key, part_name, part_sound, seat_parts, seats};

/// A point in time, counted in ticks of the written (not the heard) tempo.
pub type Tick = u64;

/// Ticks per quarter note.
pub const PPQ: u64 = 3840;

/// A moment of the written score.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub measure: usize,
    /// Whole notes from the start of the measure.
    pub onset: Beats,
}

/// One measure as played; a repeat gives the same measure more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayedBar {
    pub measure: usize,
    pub start: Tick,
    pub length: Tick,
    /// The beats of this bar that graces sound ahead of, as the tick from the
    /// bar's start and how long before it they begin. Sorted by beat. Those of
    /// the first beat sound at the end of the bar before.
    leads: Vec<(Tick, Tick)>,
}

impl PlayedBar {
    /// Notes graces that begin `lead` ticks before the beat at `beat`; of
    /// several voices the longest counts.
    fn lead_in(&mut self, beat: Tick, lead: Tick) {
        match self.leads.binary_search_by_key(&beat, |&(at, _)| at) {
            Ok(index) => self.leads[index].1 = self.leads[index].1.max(lead),
            Err(index) => self.leads.insert(index, (beat, lead)),
        }
    }
}

/// A MIDI note number, or a General MIDI drum key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Pitch(u8),
    Drum(u8),
}

/// One note as played. A chain of tied notes is one of these, from the start of
/// the first to where the last stops sounding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayedNote {
    /// The written note, or for a chain the first of them.
    pub id: Id,
    /// The number of its seat in [`seats`], which is its part's where the part
    /// plays its own sound and no quarter tone.
    pub seat: usize,
    /// The staff the note's voice is on, whatever staff the chord is drawn on.
    pub staff: usize,
    pub key: Key,
    pub velocity: u8,
    pub start: Tick,
    pub length: Tick,
}

/// The tempo from a tick on, in quarter notes per minute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo {
    pub at: Tick,
    pub quarters_per_minute: f64,
}

/// A stretch where the sustain pedal of a seat is down. The notes of the seat
/// that end inside it go on sounding until it comes up; it changes no note's
/// length. Every seat of a part has the pedals of the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pedal {
    pub seat: usize,
    /// Where it goes down.
    pub start: Tick,
    /// Where it comes up, after `start` and at most at the end of the
    /// performance.
    pub end: Tick,
}

/// What a score sounds like: its bars in the order played, their notes, the
/// pedal and the tempo.
#[derive(Debug, Clone, PartialEq)]
pub struct Performance {
    /// In playing order, without gaps.
    pub bars: Vec<PlayedBar>,
    /// Sorted by start.
    pub notes: Vec<PlayedNote>,
    /// Sorted by start. Those of one seat do not overlap, and one that ends
    /// where the next starts is a change of pedal there.
    pub pedals: Vec<Pedal>,
    /// Sorted; the first is at 0, and none equals the one before it.
    pub tempos: Vec<Tempo>,
    /// Where the last bar ends.
    pub length: Tick,
}

/// Plays the measures in `order`, each time it names them. A measure the score
/// does not have is left out.
///
/// Every part and staff is performed, so that a player can leave some out
/// without performing again.
pub fn perform(score: &Score, order: &[usize]) -> Performance {
    let lengths = bar_lengths(score);
    let mut bars = Vec::with_capacity(order.len());
    let mut length: Tick = 0;
    for &measure in order {
        let Some(&bar_length) = lengths.get(measure) else {
            continue;
        };
        bars.push(PlayedBar {
            measure,
            start: length,
            length: bar_length,
            leads: Vec::new(),
        });
        length = length.saturating_add(bar_length);
    }
    let dynamics = dynamics::dynamics(score, &lengths);
    let notes = notes::played_notes(score, &mut bars, &dynamics);
    let pedals = pedal::pedals(score, &lengths, &bars);
    let tempos = tempo::tempos(score, &lengths, &bars);
    Performance {
        bars,
        notes,
        pedals,
        tempos,
        length,
    }
}

impl Performance {
    /// The index in `bars` and the moment at a tick. While graces sound ahead
    /// of a beat the moment is that beat, next to which they are drawn, also
    /// where they sound in the bar before. The end of the last bar and anything
    /// after it is no moment of the score, and a bar with no length holds
    /// none.
    pub fn moment_at(&self, at: Tick) -> Option<(usize, Moment)> {
        let index = self
            .bars
            .partition_point(|bar| bar.start <= at)
            .checked_sub(1)?;
        let bar = &self.bars[index];
        let within = at - bar.start;
        if within >= bar.length {
            return None;
        }
        let ahead = bar
            .leads
            .iter()
            .find(|&&(beat, lead)| (beat.saturating_sub(lead)..beat).contains(&within));
        let next = self.bars.get(index + 1);
        let (index, within) = match (ahead, next.and_then(|next| next.leads.first())) {
            (Some(&(beat, _)), _) => (index, beat),
            (None, Some(&(0, lead))) if bar.length - within <= lead => (index + 1, 0),
            _ => (index, within),
        };
        let onset = Beats::new(i64::try_from(within).ok()?, 4 * PPQ as i64);
        Some((
            index,
            Moment {
                measure: self.bars[index].measure,
                onset,
            },
        ))
    }

    /// The tick of a moment. With several passes: the pass at `near` (an index
    /// in `bars`) if it plays that measure, else the first one after it, else
    /// the last before. A measure that is never played has none. An onset past
    /// the end of the bar is its end. A beat that graces lead to is where they
    /// begin, so that playing from it has them.
    pub fn tick_of(&self, moment: Moment, near: usize) -> Option<Tick> {
        let plays = |bar: &PlayedBar| bar.measure == moment.measure;
        let index = self
            .bars
            .iter()
            .skip(near)
            .position(plays)
            .map(|found| near + found)
            .or_else(|| self.bars.iter().take(near).rposition(plays))?;
        let bar = &self.bars[index];
        let within = ticks(moment.onset).min(bar.length);
        let lead = bar
            .leads
            .iter()
            .find(|&&(beat, _)| beat == within)
            .map_or(0, |&(_, lead)| lead);
        Some(bar.start.saturating_add(within).saturating_sub(lead))
    }
}
