//! One thing to say about a score or a script, and where it is.

use std::fmt;

use otofu_model::Score;
use serde::Serialize;

use crate::place;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    /// Worth a look, and possibly meant.
    Hint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub code: &'static str,
    /// The number printed on the bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<u32>,
    /// The bar counted from 1, which tells apart bars of one number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Counted from 1 within its part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staff: Option<usize>,
    /// As the text form numbers it; see [`place::voice_number`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beat: Option<String>,
    /// Line of the script.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub message: String,
    /// Whether another bar has this one's number, so that it can only be named
    /// by its position.
    #[serde(skip)]
    pub by_position: bool,
    /// What a `range` finding says of its note, for folding them.
    #[serde(skip)]
    pub(crate) outside: Option<Outside>,
}

/// A note its part's instrument lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outside {
    /// The MIDI number it sounds, and how it is spelled.
    pub midi: i32,
    pub pitch: String,
    pub below: bool,
    /// The instrument and its range, as `Flute (B3 to D7)`.
    pub of: String,
}

/// The codes whose message says which beat is meant, so that the place need
/// not.
const TELLS_ITS_BEAT: [&str; 3] = ["bar-long", "bar-short", "voice-short"];

impl Finding {
    pub fn new(severity: Severity, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity,
            code,
            bar: None,
            position: None,
            part: None,
            staff: None,
            voice: None,
            beat: None,
            line: None,
            message: message.into(),
            by_position: false,
            outside: None,
        }
    }

    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Error, code, message)
    }

    pub fn hint(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(Severity::Hint, code, message)
    }

    /// Places the finding in the bar at `index`, counted from 0.
    pub fn at_bar(mut self, score: &Score, index: usize) -> Self {
        let number = place::number(score, index);
        self.bar = number;
        self.position = Some(index + 1);
        self.by_position = (0..score.measure_count())
            .any(|other| other != index && place::number(score, other) == number);
        self
    }

    /// Places the finding in a part, both counted from 0.
    pub fn in_part(mut self, score: &Score, part: usize) -> Self {
        self.part = place::part_ids(score).into_iter().nth(part);
        self
    }

    /// Places the finding on a staff, part and staff counted from 0.
    pub fn on_staff(mut self, score: &Score, part: usize, staff: usize) -> Self {
        self.staff = Some(staff + 1);
        self.in_part(score, part)
    }
}

impl Finding {
    /// The part, staff and voice, as `P1.2v2`: the line of the text form that
    /// holds the music meant.
    pub(crate) fn voice_line(&self) -> Option<String> {
        let mut name = self.part.clone()?;
        if let Some(staff) = self.staff {
            name.push_str(&format!(".{staff}"));
        }
        if let Some(voice) = self.voice.filter(|&voice| voice > 1) {
            name.push_str(&format!("v{voice}"));
        }
        Some(name)
    }

    /// The bar and the voice, as `bar 3 P1.2`, or as much of it as there is.
    pub(crate) fn place(&self) -> String {
        let mut place = Vec::new();
        match (self.bar, self.position) {
            (Some(bar), _) if !self.by_position => place.push(format!("bar {bar}")),
            (_, Some(position)) => place.push(format!("bar #{position}")),
            _ => {}
        }
        place.extend(self.voice_line());
        place.join(" ")
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Hint => "hint",
        };
        write!(out, "{severity} {}: ", self.code)?;

        let mut place = self.place();
        if let Some(line) = self.line {
            place = match place.is_empty() {
                true => format!("line {line}"),
                false => format!("{place} (line {line})"),
            };
        }
        if let Some(beat) = &self.beat
            && !TELLS_ITS_BEAT.contains(&self.code)
            && !place.is_empty()
        {
            place.push_str(&format!(", beat {beat}"));
        }
        if !place.is_empty() {
            write!(out, "{place}: ")?;
        }
        out.write_str(&self.message)
    }
}
