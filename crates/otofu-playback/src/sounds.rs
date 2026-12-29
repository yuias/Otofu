use otofu_model::{
    Event, NotePlacement, NoteheadShape, Part, Score, Step, instrument::name_words,
    percussion::DRUM_KEYS,
};

use crate::notes::raised_measures;

/// What plays a part or a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartSound {
    /// A General MIDI program, counted from 0.
    pub program: u8,
    /// Tuned a quarter tone up.
    pub raised: bool,
}

/// A MIDI channel with one sound and one tuning, which is what notes and pedals
/// are played on. A part that changes to another sound inside the piece has one
/// for each, and a sound that plays quarter tones has one more, tuned a quarter
/// tone up. So no program changes and no pitch bends while the music plays: a
/// start anywhere, a repeat or a jump needs nothing, and a note that rings over
/// a change keeps its sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    pub part: usize,
    pub program: u8,
    /// Plays the notes that lie a quarter tone above a key, on that key.
    pub raised: bool,
    /// Has the part's own program, which a sound chosen by hand replaces.
    pub own: bool,
}

/// The seats of a score. The first of each part come first, in score order, so
/// that without a change of instrument or a quarter tone a seat's number is its
/// part's. Then, part by part, one for each further program the part changes to,
/// and one raised for each of its programs that plays a quarter tone, its own
/// first.
///
/// Reads every note, so a caller that asks on every frame keeps the answer.
pub fn seats(score: &Score) -> Vec<Seat> {
    let mut seats: Vec<Seat> = (0..score.parts.len())
        .map(|part| Seat {
            part,
            program: part_sound(score, part).program,
            raised: false,
            own: true,
        })
        .collect();
    for part in 0..score.parts.len() {
        let own = seats[part];
        let first = seats.len();
        seats.extend(further(score, part).into_iter().map(|program| Seat {
            program,
            own: false,
            ..own
        }));
        let measures = raised_measures(score, part);
        if measures.is_empty() {
            continue;
        }
        let mut plays = Vec::new();
        for (stretch, _) in score.parts[part].stretches() {
            if measures[stretch.clone()].contains(&true) {
                plays.push(changed_program(score, part, stretch.start).unwrap_or(own.program));
            }
        }
        let raised: Vec<Seat> = std::iter::once(own)
            .chain(seats[first..].iter().copied())
            .filter(|seat| plays.contains(&seat.program))
            .map(|seat| Seat {
                raised: true,
                ..seat
            })
            .collect();
        seats.extend(raised);
    }
    seats
}

/// The part of each of [`seats`].
pub fn seat_parts(score: &Score) -> Vec<usize> {
    seats(score).into_iter().map(|seat| seat.part).collect()
}

/// The number in `seats`, those of the score, of the seat that plays a note in
/// `measure` of the part at `part`, raised or not. The part's first where there
/// is none, which is where there is no such note.
pub(crate) fn seat_at(
    score: &Score,
    seats: &[Seat],
    part: usize,
    measure: usize,
    raised: bool,
) -> usize {
    let program = changed_program(score, part, measure).unwrap_or(seats[part].program);
    seats
        .iter()
        .position(|seat| seat.part == part && seat.program == program && seat.raised == raised)
        .unwrap_or(part)
}

/// The programs the part at `part` needs beside its own, each once, in the order
/// of the bars that first ask for them.
fn further(score: &Score, part: usize) -> Vec<u8> {
    let held = &score.parts[part];
    let mut programs = Vec::new();
    if !held.switches() {
        return programs;
    }
    let own = part_sound(score, part).program;
    for (measures, _) in held.stretches() {
        if let Some(program) = changed_program(score, part, measures.start)
            && program != own
            && !programs.contains(&program)
        {
            programs.push(program);
        }
    }
    programs
}

/// The program of what a change of instrument has put in `measure`. `None` where
/// the part plays its own there, or where the instrument is not known or has no
/// program.
fn changed_program(score: &Score, part: usize, measure: usize) -> Option<u8> {
    score.parts[part].switch_at(measure)?;
    let instrument = score.instrument_at(part, measure)?;
    // The part's own instrument sounds as the part does, whose program may come
    // from a word of its name that the instrument's row does not answer to:
    // "Bass" with no words is a double bass to the rules and an acoustic bass to
    // the words here.
    let own = [score.instrument_of(part), score.played_instrument(part)];
    if own.contains(&Some(instrument)) {
        return None;
    }
    instrument.row().program
}

/// Terms are lower case. A Latin term matches whole words, except that its last
/// word may end a longer one ("Bassklarinette") and take a plural ending;
/// a Japanese term matches anywhere, since Japanese has no spaces. The longest
/// term found decides, so "bass clarinet" is a clarinet and "english horn" is
/// not a horn.
const PROGRAMS: &[(u8, &[&str])] = &[
    (
        72,
        &[
            "piccolo",
            "ottavino",
            "kleine flöte",
            "piccoloflöte",
            "ピッコロ",
        ],
    ),
    (
        73,
        &["flute", "flauto", "flauti", "flöte", "flöten", "フルート"],
    ),
    (68, &["oboe", "oboi", "hautbois", "オーボエ"]),
    (
        69,
        &[
            "english horn",
            "cor anglais",
            "corno inglese",
            "englischhorn",
            "イングリッシュホルン",
            "コーラングレ",
        ],
    ),
    (
        71,
        &[
            "clarinet",
            "clarinetto",
            "clarinetti",
            "klarinette",
            "clarinette",
            "クラリネット",
        ],
    ),
    (
        70,
        &[
            "bassoon",
            "contrabassoon",
            "fagotto",
            "fagotti",
            "contrafagotto",
            "fagott",
            "kontrafagott",
            "ファゴット",
            "バスーン",
        ],
    ),
    (
        64,
        &[
            "soprano sax",
            "soprano saxophone",
            "sopransaxophon",
            "sax soprano",
            "saxophone soprano",
            "sassofono soprano",
            "sopransax",
            "ソプラノサックス",
            "ソプラノサクソフォン",
        ],
    ),
    (
        // A bare saxophone is an alto, the commonest one.
        65,
        &[
            "alto sax",
            "alto saxophone",
            "altsaxophon",
            "alt saxophon",
            "sax alto",
            "saxophone alto",
            "sassofono alto",
            "altsax",
            "saxophone",
            "saxophon",
            "saxofone",
            "sassofono",
            "sax",
            "アルトサックス",
            "アルトサクソフォン",
            "サックス",
            "サクソフォン",
            "サクソフォーン",
        ],
    ),
    (
        66,
        &[
            "tenor sax",
            "tenor saxophone",
            "tenorsaxophon",
            "tenor saxophon",
            "sax tenor",
            "sax tenore",
            "saxophone tenor",
            "sassofono tenore",
            "tenorsax",
            "テナーサックス",
            "テナーサクソフォン",
        ],
    ),
    (
        67,
        &[
            "baritone sax",
            "baritone saxophone",
            "bari sax",
            "bari saxophone",
            "baritonsaxophon",
            "bariton saxophon",
            "sax baritone",
            "sax baritono",
            "sassofono baritono",
            "baritonsax",
            "barisax",
            "バリトンサックス",
            "バリトンサクソフォン",
        ],
    ),
    (
        60,
        &[
            "horn",
            "corno",
            "corni",
            "cor",
            "hörner",
            "waldhorn",
            "ホルン",
        ],
    ),
    (
        56,
        &[
            "trumpet",
            "tromba",
            "trombe",
            "trompete",
            "trompette",
            "トランペット",
        ],
    ),
    // General MIDI has neither a cornet nor a flugelhorn, nor a euphonium: the
    // nearest brass stands in.
    (
        56,
        &[
            "cornet",
            "cornetta",
            "kornett",
            "flugelhorn",
            "flügelhorn",
            "コルネット",
            "フリューゲルホルン",
        ],
    ),
    (57, &["trombone", "tromboni", "posaune", "トロンボーン"]),
    (
        58,
        &[
            "tuba",
            "euphonium",
            "eufonio",
            "テューバ",
            "チューバ",
            "ユーフォニアム",
            "ユーフォニウム",
        ],
    ),
    (
        74,
        &["recorder", "blockflöte", "flauto dolce", "リコーダー"],
    ),
    (
        21,
        &["accordion", "fisarmonica", "akkordeon", "アコーディオン"],
    ),
    (24, &["ukulele", "ウクレレ"]),
    (
        47,
        &[
            "timpani",
            "timpano",
            "kettledrum",
            "pauke",
            "pauken",
            "ティンパニ",
        ],
    ),
    (9, &["glockenspiel", "グロッケンシュピール", "グロッケン"]),
    (8, &["celesta", "celeste", "チェレスタ"]),
    (
        11,
        &[
            "vibraphone",
            "vibraphon",
            "vibrafono",
            "vibes",
            "ヴィブラフォン",
            "ビブラフォン",
        ],
    ),
    (12, &["marimba", "マリンバ"]),
    (
        13,
        &["xylophone", "xylophon", "xilofono", "シロフォン", "木琴"],
    ),
    (
        14,
        &[
            "tubular bells",
            "tubular bell",
            "chimes",
            "campane",
            "röhrenglocken",
            "チューブラーベル",
            "チューブラベル",
        ],
    ),
    (46, &["harp", "arpa", "harfe", "ハープ"]),
    (19, &["organ", "organo", "orgel", "オルガン"]),
    (
        6,
        &[
            "harpsichord",
            "cembalo",
            "clavicembalo",
            "チェンバロ",
            "ハープシコード",
        ],
    ),
    (24, &["guitar", "chitarra", "gitarre", "ギター"]),
    (
        27,
        &[
            "electric guitar",
            "chitarra elettrica",
            "e gitarre",
            "エレキギター",
            "エレクトリックギター",
        ],
    ),
    (
        33,
        &[
            "electric bass",
            "bass guitar",
            "bassgitarre",
            "e bass",
            "エレキベース",
            "エレクトリックベース",
            "ベースギター",
        ],
    ),
    (
        40,
        &[
            "violin",
            "violini",
            "violino",
            "violine",
            "geige",
            "violon",
            "ヴァイオリン",
            "バイオリン",
        ],
    ),
    (41, &["viola", "viole", "bratsche", "ヴィオラ", "ビオラ"]),
    (
        42,
        &[
            "cello",
            "celli",
            "violoncello",
            "violoncelli",
            "violoncelle",
            "チェロ",
        ],
    ),
    (
        43,
        &[
            "double bass",
            "string bass",
            "contrabass",
            "contrabbasso",
            "contrabbassi",
            "kontrabass",
            "kontrabaß",
            "contrebasse",
            "コントラバス",
        ],
    ),
    (
        48,
        &[
            "strings",
            "string",
            "streicher",
            "archi",
            "弦楽",
            "ストリングス",
        ],
    ),
    (
        52,
        &[
            "choir",
            "chorus",
            "coro",
            "chor",
            "voice",
            "vocal",
            "voci",
            "canto",
            "gesang",
            "合唱",
            "声楽",
            "歌",
            "コーラス",
            "ボーカル",
            "ヴォーカル",
        ],
    ),
];

/// A name that is a voice only where the part has lyrics.
const VOICES: &[&str] = &[
    "soprano",
    "sopran",
    "mezzo",
    "alto",
    "alt",
    "contralto",
    "tenor",
    "tenore",
    "baritone",
    "bariton",
    "baritono",
    "bari",
    "bass",
    "basso",
    "ソプラノ",
    "アルト",
    "テナー",
    "バリトン",
    "バス",
];

/// What a bass is without lyrics.
const BASSES: &[&str] = &["bass", "basso", "ベース", "バス"];

/// What names a drum, for a note that sits nowhere in the table of positions.
const DRUMS: &[(u8, &[&str])] = &[
    (
        36,
        &[
            "bass drum",
            "bassdrum",
            "kick",
            "grancassa",
            "große trommel",
            "大太鼓",
            "バスドラム",
            "バスドラ",
        ],
    ),
    (49, &["cymbal", "piatti", "becken", "シンバル"]),
    (81, &["triangle", "triangolo", "triangel", "トライアングル"]),
    (54, &["tambourine", "tamburello", "tamburin", "タンバリン"]),
    (76, &["wood block", "woodblock", "ウッドブロック"]),
];

/// The program of the part at `part`: its instrument's where it has one, else
/// from its name, or from its group's name where the name is only its players'
/// numbers. Piano where nothing matches.
pub fn part_sound(score: &Score, part: usize) -> PartSound {
    let Some(found) = score.parts.get(part) else {
        return PartSound {
            program: 0,
            raised: false,
        };
    };
    if let Some(program) = found.instrument.and_then(|own| own.row().program) {
        return PartSound {
            program,
            raised: false,
        };
    }
    let words = name_words(&part_name(score, part));
    let program = longest(&words, PROGRAMS).unwrap_or_else(|| {
        if has_lyrics(found) && VOICES.iter().any(|term| has(&words, term)) {
            52
        } else if BASSES.iter().any(|term| has(&words, term)) {
            32
        } else {
            0
        }
    });
    PartSound {
        program,
        raised: false,
    }
}

/// The General MIDI drum key of a note of the part at `part`.
///
/// `position` is the step and octave of the place the note is drawn at, as
/// read in a treble clef, which is how an unpitched note keeps it. A pitched
/// note under a percussion clef is not drawn at its own pitch, so the caller
/// converts it first. A note of the part at the same place, with the same head,
/// that states its sound decides: a note entered on a line is the drum already
/// written there. Otherwise a table of the usual drum set does, and a head or
/// position it does not know leaves the part's name to decide, and then a snare
/// drum.
pub fn drum_key(
    score: &Score,
    part: usize,
    position: Option<(Step, i8)>,
    head: NoteheadShape,
) -> u8 {
    use NoteheadShape::{CircleX, Diamond, Triangle, X};
    use Step::{A, B, C, D, E, F, G};
    if let Some(stated) = stated_sound(score, part, position, head) {
        return stated;
    }
    let x = head == X;
    let at = position.and_then(|(step, octave)| match (step, octave) {
        (F, 4) => Some(36),
        (D, 4) => Some(44),
        (G, 4) => Some(41),
        (A, 4) => Some(43),
        (B, 4) => Some(45),
        (C, 5) => Some(if x { 37 } else { 38 }),
        (D, 5) => Some(if x { 54 } else { 47 }),
        (E, 5) => Some(if head == Triangle { 56 } else { 48 }),
        (F, 5) => Some(match head {
            X => 51,
            Diamond => 53,
            _ => 50,
        }),
        (G, 5) => Some(if head == CircleX { 46 } else { 42 }),
        (A, 5) => Some(49),
        (B, 5) => Some(57),
        _ => None,
    });
    at.or_else(|| longest(&name_words(&part_name(score, part)), DRUMS))
        .unwrap_or(38)
}

/// The sound of the first note of the part that states one and is drawn at
/// `position` with `head`.
fn stated_sound(
    score: &Score,
    part: usize,
    position: Option<(Step, i8)>,
    head: NoteheadShape,
) -> Option<u8> {
    score
        .parts
        .get(part)?
        .staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(&chord.notes),
            Event::Rest(_) => None,
        })
        .flatten()
        .filter(|note| note.head == head)
        .find_map(|note| match note.placement {
            NotePlacement::Unpitched {
                display,
                sound: Some(key),
            } if display == position && DRUM_KEYS.contains(&key) => Some(key),
            _ => None,
        })
}

/// See [`Score::part_name`].
pub fn part_name(score: &Score, part: usize) -> String {
    score.part_name(part)
}

fn has_lyrics(part: &Part) -> bool {
    part.staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
}

fn is_japanese(term: &str) -> bool {
    term.chars()
        .next()
        .is_some_and(|c| matches!(c, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}'))
}

fn has(words: &[String], term: &str) -> bool {
    if is_japanese(term) {
        // Joined, so that "テナー・サックス" and "テナー サックス" read as one word.
        return words.concat().contains(term);
    }
    let term = name_words(term);
    let Some((last, head)) = term.split_last() else {
        return false;
    };
    words.windows(term.len()).any(|window| {
        let (end, start) = window.split_last().expect("a window is never empty");
        // The last word may be a plural, and may end a compound.
        let end = end.as_str();
        let bases = [
            end,
            end.strip_suffix('s').unwrap_or(end),
            end.strip_suffix("es").unwrap_or(end),
        ];
        start == head
            && bases.iter().any(|base| {
                *base == last || (last.chars().count() >= 3 && base.ends_with(last.as_str()))
            })
    })
}

fn longest(words: &[String], table: &[(u8, &[&str])]) -> Option<u8> {
    table
        .iter()
        .flat_map(|&(value, terms)| terms.iter().map(move |term| (value, term)))
        .filter(|(_, term)| has(words, term))
        .max_by_key(|(_, term)| term.chars().count())
        .map(|(value, _)| value)
}
