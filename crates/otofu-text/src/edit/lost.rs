use crate::finding::Finding;
use crate::form::{self};
use otofu_model::{Event, Score};

/// What `show` names that goes with the note or bar that has it.
pub(super) const OF_EVENTS: [&str; 14] = [
    "a two-note tremolo",
    "a mid-bar clef",
    "a clef of another kind",
    "a tuplet without number or bracket",
    "a fingering of other text",
    "cue notes",
    "hidden notes",
    "noteheads of another shape",
    "an arpeggio with an arrow or bracket",
    "an ornament with a sign",
    "a delayed or slashed turn",
    "a fermata of another shape",
    "a breath mark of another shape",
    "two syllables of one verse",
];

/// What the form cannot write of an event, which goes with it.
pub(super) fn unwritten(event: &Event) -> Vec<&'static str> {
    use otofu_model::{Arpeggio, FermataShape, NoteheadShape};
    let mut held = Vec::new();
    if event
        .fermata()
        .is_some_and(|fermata| fermata.shape != FermataShape::Normal)
    {
        held.push("a fermata of another shape");
    }
    match event {
        Event::Rest(rest) => {
            if rest.cue {
                held.push("cue notes");
            }
        }
        Event::Chord(chord) => {
            if chord.cue {
                held.push("cue notes");
            }
            if chord.notes.iter().any(|note| !note.visible) {
                held.push("hidden notes");
            }
            if chord
                .notes
                .iter()
                .any(|note| note.head != NoteheadShape::Normal || note.filled.is_some())
            {
                held.push("noteheads of another shape");
            }
            if chord
                .arpeggio
                .is_some_and(|held| held != Arpeggio::Rolled { direction: None })
            {
                held.push("an arpeggio with an arrow or bracket");
            }
            if let Some(ornament) = chord.ornament {
                if ornament.accidental_above.is_some() || ornament.accidental_below.is_some() {
                    held.push("an ornament with a sign");
                } else if !form::ORNAMENTS
                    .iter()
                    .any(|(_, named)| *named == ornament.kind)
                {
                    held.push("a delayed or slashed turn");
                }
            }
            if chord.articulations.iter().any(|articulation| {
                !form::ARTICULATIONS
                    .iter()
                    .any(|(_, named)| named == articulation)
            }) {
                held.push("a breath mark of another shape");
            }
        }
    }
    held
}

pub(super) fn add_lost(lost: &mut Vec<Finding>, finding: Finding) {
    let said = |held: &Finding| {
        (
            held.position,
            held.part.clone(),
            held.staff,
            held.message.clone(),
        )
    };
    if !lost.iter().any(|held| said(held) == said(&finding)) {
        lost.push(finding);
    }
}

/// Puts on `finding` the staff and voice a comment of `show` names.
pub(super) fn place_named(finding: &mut Finding, score: &Score, ids: &[String], named: &str) {
    for (part, id) in ids.iter().enumerate() {
        let staves = score.parts[part].staves.len();
        for staff in 0..staves {
            let name = match staves {
                1 => id.clone(),
                _ => format!("{id}.{}", staff + 1),
            };
            let voice = match named.strip_prefix(&name) {
                Some("") => Some(1),
                Some(rest) => rest.strip_prefix('v').and_then(|voice| voice.parse().ok()),
                None => None,
            };
            if let Some(voice) = voice {
                finding.part = Some(id.clone());
                finding.staff = Some(staff + 1);
                finding.voice = Some(voice);
                return;
            }
        }
    }
}
