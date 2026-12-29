//! The drums of a percussion staff: the names the text has for them, and which
//! notes those names stand for.

use otofu_model::percussion::drum;
use otofu_model::{Note, NotePlacement, Pitch, Score, Step};
use otofu_playback::drum_key;

use crate::form::{Head, Token, signed_name};

/// The names `show` writes, each with its General MIDI key.
pub const NAMES: [(&str, u8); 18] = [
    ("bd", 36),
    ("sn", 38),
    ("stick", 37),
    ("clap", 39),
    ("hh", 42),
    ("hh-open", 46),
    ("hh-pedal", 44),
    ("tom-high", 50),
    ("tom-mid", 47),
    ("tom-low", 45),
    ("tom-floor", 41),
    ("crash", 49),
    ("ride", 51),
    ("bell", 53),
    ("splash", 55),
    ("china", 52),
    ("cowbell", 56),
    ("tambourine", 54),
];

/// Other words a script may say, each for one drum that no other word could
/// mean. A numbered tom is not among them, since kits count them differently.
const ALSO: [(&str, &str); 5] = [
    ("kick", "bd"),
    ("snare", "sn"),
    ("hihat", "hh"),
    ("hihat-open", "hh-open"),
    ("hihat-pedal", "hh-pedal"),
];

/// The name of the drum of `key`, where the text has one.
pub fn name(key: u8) -> Option<&'static str> {
    NAMES
        .iter()
        .find(|&&(_, held)| held == key)
        .map(|&(name, _)| name)
}

/// The key of the drum `word` names.
pub fn key(word: &str) -> Option<u8> {
    let word = word.to_ascii_lowercase();
    let word = ALSO
        .iter()
        .find(|&&(other, _)| other == word)
        .map_or(word.as_str(), |&(_, name)| name);
    NAMES
        .iter()
        .find(|&&(name, _)| name == word)
        .map(|&(_, key)| key)
}

/// The names, for a message.
pub(crate) fn list() -> String {
    NAMES.map(|(name, _)| name).join(" ")
}

/// Where on the staff a note stands, as a natural pitch read in a treble clef,
/// which is how an unpitched note keeps its place. One that names none is on
/// the middle line.
fn place(display: Option<(Step, i8)>) -> Pitch {
    let (step, octave) = display.unwrap_or((Step::B, 4));
    Pitch::new(step, 0, octave)
}

/// The head that writes the drum of `key`.
pub(crate) fn head(key: u8) -> Head {
    Head {
        pitch: place(drum(key).0),
        drum: Some(key),
        sign_named: None,
        sign: Default::default(),
        tie: false,
    }
}

/// The note a head stands for.
pub(crate) fn note(head: &Head) -> Note {
    let Some(key) = head.drum else {
        let mut note = Note::new(head.pitch);
        note.accidental = head.sign_named;
        return note;
    };
    let (display, shape) = drum(key);
    let mut note = Note::placed(NotePlacement::Unpitched {
        display,
        sound: Some(key),
    });
    note.head = shape;
    note
}

/// What a note or a head is told by: its pitch, or its place and its drum.
pub(crate) type Tone = (Pitch, Option<u8>);

/// The order of the notes of a chord, from the lowest up. Several drums share
/// a place, which their keys then part.
pub(crate) fn order((pitch, drum): Tone) -> (i32, i8, Option<u8>) {
    (pitch.diatonic_position(), pitch.alter_quarters, drum)
}

/// The drum that is alone in being written at this place with this head.
fn only_at(display: Option<(Step, i8)>, shape: otofu_model::NoteheadShape) -> Option<u8> {
    let mut there = NAMES
        .iter()
        .filter(|&&(_, key)| drum(key) == (display, shape));
    match (there.next(), there.next()) {
        (Some(&(_, key)), None) => Some(key),
        _ => None,
    }
}

/// What `note` is told by. A drum the text has no name for and that states no
/// sound counts as key 0; nothing writes it, so it is never taken for another.
pub(crate) fn tone(note: &Note) -> Tone {
    match note.placement {
        NotePlacement::Pitched(pitch) => (pitch, None),
        NotePlacement::Unpitched { display, sound } => {
            let key = sound.or_else(|| only_at(display, note.head));
            (place(display), Some(key.unwrap_or(0)))
        }
    }
}

/// The key of the name that writes the unpitched `note` of the part at `part`.
/// `None` where no name says all of it: the note stands at the place and has
/// the head the name is written with, and plays that drum.
pub fn written(score: &Score, part: usize, note: &Note) -> Option<u8> {
    let NotePlacement::Unpitched { display, sound } = note.placement else {
        return None;
    };
    let key = sound.or_else(|| only_at(display, note.head))?;
    let usual = name(key).is_some() && drum(key) == (display, note.head);
    // A note that states no sound plays what its neighbours at that place do.
    (usual && (sound.is_some() || drum_key(score, part, display, note.head) == key)).then_some(key)
}

/// Why a line cannot stand on its staff: a drum's name under a pitched clef,
/// or a pitch where names are written. `percussion` is the clef in force,
/// followed through the line. `pitches` lets them stand on a percussion staff,
/// for one that a file already has them on.
pub(crate) fn misplaced(tokens: &[Token], percussion: &mut bool, pitches: bool) -> Option<String> {
    let mut found = None;
    for token in tokens {
        match token {
            Token::Clef(clef) => *percussion = clef.shape == otofu_model::ClefShape::Percussion,
            Token::Tuplet { events, .. } => {
                found = found.or(misplaced(events, percussion, pitches));
            }
            Token::Event(event) => {
                let graces = event.graces.iter().flat_map(|group| &group.notes);
                let heads = graces
                    .chain([event])
                    .filter_map(|event| match &event.body {
                        crate::form::Body::Notes(heads) => Some(heads),
                        _ => None,
                    })
                    .flatten();
                for head in heads {
                    found = found.or_else(|| match head.drum {
                        Some(_) if !*percussion => Some(format!(
                            "{head} is a drum, which stands only on a staff with clefs=percussion"
                        )),
                        None if *percussion && !pitches => Some(format!(
                            "{} is a pitch on a percussion staff; write the drum's name: {}",
                            signed_name(head.pitch, head.sign_named),
                            list()
                        )),
                        _ => None,
                    });
                }
            }
        }
    }
    found
}
