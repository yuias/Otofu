//! The range of a part's instrument, as far as the part or its name tells it.
//!
//! The ranges and the reader of names are in `otofu_model::instrument::names`.
//! A row of words without a range is passed over as if it were not there, so
//! that the hint is not wrong.

use otofu_model::instrument::names::{self, TermRow, leading, note_number as number, segments};
use otofu_model::{DirectionKind, Event, NameLanguage, Score};
use otofu_playback::part_name;
use std::ops;

fn ranged(row: &TermRow) -> bool {
    row.range.is_some()
}

fn low(row: &TermRow) -> &'static str {
    row.range.expect("only rows with a range are read").0
}

fn high(row: &TermRow) -> Option<&'static str> {
    row.range.expect("only rows with a range are read").1
}

/// The instruments a player has at a time, by the instrument or the part's name.
pub(crate) struct Range {
    /// The instrument's name, else the part's, on one line.
    name: String,
    instruments: Vec<&'static TermRow>,
}

impl Range {
    /// The stretches of the part, each with what can be played there. One is
    /// left out where nothing says that for certain, and all are where the part
    /// has no change of instrument and its words speak of one.
    pub(crate) fn of(score: &Score, part: usize) -> Vec<(ops::Range<usize>, Self)> {
        let Some(held) = score.parts.get(part) else {
            return Vec::new();
        };
        let events = || {
            held.staves
                .iter()
                .flat_map(|staff| &staff.measures)
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
        };
        let lyrics = || {
            events().any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
        };
        held.stretches()
            .into_iter()
            .filter_map(|(bars, switch)| {
                // A way back to the part's own is read as the part is.
                let another = switch.filter(|switch| {
                    (switch.instrument, switch.transpose) != (held.instrument, held.transpose)
                });
                let instrument = match another {
                    Some(_) => Some(score.instrument_at(part, bars.start)?),
                    None => held.instrument,
                };
                // What was said to play goes before what the part is called.
                let name = match instrument {
                    Some(own) => own.row().name(NameLanguage::English).to_owned(),
                    None => part_name(score, part),
                };
                let instruments = instruments(&name)?;
                if instruments.iter().any(|instrument| instrument.sung) && !lyrics() {
                    return None;
                }
                // Where the changes are stated, no words have to be guessed at.
                let announced = !held.switches()
                    && events().flat_map(Event::directions).any(|direction| {
                        match &direction.kind {
                            DirectionKind::Words { text, .. } => changes(text, &instruments),
                            _ => false,
                        }
                    });
                if announced {
                    return None;
                }
                let range = Self {
                    name: name.split_whitespace().collect::<Vec<_>>().join(" "),
                    instruments,
                };
                Some((bars, range))
            })
            .collect()
    }

    /// Whether a sounding MIDI note is below the range (`true`) or above it.
    /// `octave_stated` says that the file itself puts the part's written notes
    /// an octave or more from how they sound.
    pub(crate) fn misses(&self, midi: i32, octave_stated: bool) -> Option<bool> {
        let unsaid = |instrument: &TermRow| match octave_stated {
            true => 0,
            false => 12 * i32::from(instrument.octaves),
        };
        let below = self
            .instruments
            .iter()
            .all(|instrument| midi < number(low(instrument)) - unsaid(instrument).max(0));
        let above = self.instruments.iter().all(|instrument| {
            high(instrument).is_some_and(|high| midi > number(high) - unsaid(instrument).min(0))
        });
        (below || above).then_some(below)
    }

    /// As `Flute (B3 to D7)`.
    pub(crate) fn said(&self) -> String {
        let instruments = self.instruments.iter();
        let low = instruments
            .clone()
            .map(|instrument| low(instrument))
            .min_by_key(|low| number(low))
            .unwrap_or_default();
        let high = instruments
            .map(|instrument| high(instrument))
            .collect::<Option<Vec<_>>>()
            .and_then(|highs| highs.into_iter().max_by_key(|high| number(high)));
        match high {
            Some(high) => format!("{} ({low} to {high})", self.name),
            None => format!("{} ({low} and up)", self.name),
        }
    }
}

/// The instruments a name lists, where every word of it is understood and any
/// key it states is one they are in.
fn instruments(name: &str) -> Option<Vec<&'static TermRow>> {
    names::listed(name, ranged)
        .filter(|listed| listed.keys_fit)
        .map(|listed| listed.rows)
}

/// Words that say a part takes up something else, or is tuned or played so that
/// its range is another.
const CHANGES: &[&str] = &[
    "muta",
    "take",
    "takes",
    "change",
    "nimmt",
    "nehmen",
    "prenez",
    "tune",
    "tuned",
    "tuning",
    "scordatura",
    "drop",
    "harm",
    "harmonic",
    "harmonics",
    "flageolet",
    // Short names, and instruments without a range.
    "pic",
    "picc",
    "fl",
    "ob",
    "cl",
    "klar",
    "bcl",
    "bsn",
    "fag",
    "fg",
    "hn",
    "hrn",
    "tpt",
    "trp",
    "trpt",
    "tbn",
    "pos",
    "tba",
    "vn",
    "vln",
    "vla",
    "vc",
    "cb",
    "flugel",
    "flugelhorn",
    "flügelhorn",
    "recorder",
    "sopranino",
    "basset",
];

/// Whether words above the music of a part that plays `instruments` may mean
/// that it goes on to another instrument.
fn changes(text: &str, instruments: &[&TermRow]) -> bool {
    let another = |found: &TermRow| !instruments.iter().any(|own| std::ptr::eq(*own, found));
    segments(text).iter().any(|words| {
        let to = words.first().is_some_and(|word| word == "to")
            && words.get(1).is_none_or(|word| word != "coda");
        let closed = words.concat();
        // Japanese has no spaces to find a name between.
        let japanese = ["持ち替え", "持替", "調弦", "ハーモニクス"]
            .iter()
            .any(|term| closed.contains(term))
            || names::terms()
                .iter()
                .filter(|found| ranged(found) && another(found))
                .flat_map(|found| found.words)
                .any(|term| !term.is_ascii() && closed.contains(term));
        let mut rest = words.as_slice();
        let mut named = false;
        while !rest.is_empty() {
            let found = leading(rest, ranged);
            named |= found.is_some_and(|(_, found)| another(found));
            rest = &rest[found.map_or(1, |(taken, _)| taken)..];
        }
        to || japanese || named || words.iter().any(|word| CHANGES.contains(&word.as_str()))
    })
}
