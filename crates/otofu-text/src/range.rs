//! The range of a part's instrument, as far as its name tells it.
//!
//! Ranges are of the sounding pitch (C4 is middle C), and the widest that
//! orchestralibrary.com's range table, chapter 26 of dolmetsch.com's music
//! theory or the Wikipedia article of the instrument gives. An instrument none
//! of them gives a range has none here, so that the hint is not wrong.
//!
//! A name is read more strictly than for playback: every word of it has to be
//! understood. "Bass Flute" or "Basset Horn" sounds well enough as a flute or
//! a horn, but has notes a flute or a horn lacks.

use otofu_model::{DirectionKind, Event, Score};
use otofu_playback::{name_words, part_name};

struct Instrument {
    low: &'static str,
    /// `None` where the sources leave the top to the player.
    high: Option<&'static str>,
    /// Octaves from a note as it is usually written to as it sounds. A file may
    /// leave that unsaid, and then both readings have to be out of range.
    octaves: i8,
    /// A voice, which its name means only where the part has lyrics: "Alto" may
    /// as well be a saxophone or a viola.
    sung: bool,
    /// Lower case. A plural in `s` or `es` is read too.
    terms: &'static [&'static str],
    /// The keys a name may state for it, as [`key`] writes them. One in any
    /// other key is built larger or smaller than the sources' ranges are of.
    keys: &'static [&'static str],
}

const fn played(
    low: &'static str,
    high: &'static str,
    octaves: i8,
    terms: &'static [&'static str],
) -> Instrument {
    Instrument {
        low,
        high: Some(high),
        octaves,
        sung: false,
        terms,
        keys: &["c"],
    }
}

const fn keyed(keys: &'static [&'static str], instrument: Instrument) -> Instrument {
    Instrument { keys, ..instrument }
}

const fn sung(
    low: &'static str,
    high: &'static str,
    octaves: i8,
    terms: &'static [&'static str],
) -> Instrument {
    Instrument {
        sung: true,
        keys: &[],
        ..played(low, high, octaves, terms)
    }
}

/// Where one term stands for several instruments, its row spans all of them.
const INSTRUMENTS: &[Instrument] = &[
    played(
        "D5",
        "C8",
        1,
        &[
            "piccolo",
            "piccolo flute",
            "piccolo flöte",
            "piccoloflöte",
            "kleine flöte",
            "petite flûte",
            "flauto piccolo",
            "ottavino",
            "ピッコロ",
        ],
    ),
    played(
        "B3",
        "D7",
        0,
        &[
            "flute",
            "flûte",
            "flauto",
            "flauti",
            "flöte",
            "flöten",
            "große flöte",
            "grande flûte",
            "フルート",
        ],
    ),
    keyed(
        &["g"],
        played(
            "G3",
            "G6",
            0,
            &[
                "alto flute",
                "altflöte",
                "alt flöte",
                "flauto contralto",
                "flauto in sol",
                "flûte alto",
                "flûte en sol",
                "アルトフルート",
            ],
        ),
    ),
    // A recorder of no stated size may be one no source gives a range.
    played(
        "C5",
        "G7",
        0,
        &[
            "soprano recorder",
            "descant recorder",
            "sopranblockflöte",
            "sopran blockflöte",
            "flauto dolce soprano",
            "ソプラノリコーダー",
        ],
    ),
    keyed(
        &["f"],
        played(
            "F4",
            "C7",
            0,
            &[
                "alto recorder",
                "treble recorder",
                "altblockflöte",
                "alt blockflöte",
                "flauto dolce contralto",
                "アルトリコーダー",
            ],
        ),
    ),
    played("Bb3", "A6", 0, &["oboe", "oboi", "hautbois", "オーボエ"]),
    keyed(
        &["f"],
        played(
            "E3",
            "C6",
            0,
            &[
                "english horn",
                "cor anglais",
                "corno inglese",
                "englisch horn",
                "englischhorn",
                "イングリッシュホルン",
                "コールアングレ",
                "コーラングレ",
            ],
        ),
    ),
    // In B flat, A or E flat.
    keyed(
        &["bb", "a", "eb"],
        played(
            "C#3",
            "Eb7",
            0,
            &[
                "clarinet",
                "clarinetto",
                "clarinetti",
                "clarinette",
                "klarinette",
                "klarinetten",
                "a klarinette",
                "クラリネット",
            ],
        ),
    ),
    keyed(
        &["bb"],
        played(
            "Bb1",
            "Bb5",
            0,
            &[
                "bass clarinet",
                "bassklarinette",
                "bass klarinette",
                "clarinetto basso",
                "clarinette basse",
                "clarone",
                "バスクラリネット",
            ],
        ),
    ),
    // "B" is B flat in German and may be short for "bass".
    keyed(
        &["bb"],
        played("Bb1", "Eb7", 0, &["b clarinet", "b klarinette"]),
    ),
    played(
        "A1",
        "Eb5",
        0,
        &[
            "bassoon",
            "basson",
            "fagott",
            "fagotte",
            "fagotto",
            "fagotti",
            "ファゴット",
            "バスーン",
        ],
    ),
    played(
        "Bb0",
        "C4",
        -1,
        &[
            "contrabassoon",
            "contra bassoon",
            "double bassoon",
            "contrafagotto",
            "kontrafagott",
            "contrebasson",
            "コントラファゴット",
            "コントラバスーン",
        ],
    ),
    // "C" may be short for "contra".
    played("Bb0", "Eb5", 0, &["c bassoon", "c fagott"]),
    keyed(
        &["bb"],
        played(
            "Ab3",
            "F7",
            0,
            &[
                "soprano sax",
                "soprano saxophone",
                "sopransax",
                "sopransaxophon",
                "sax soprano",
                "saxophone soprano",
                "sassofono soprano",
                "ソプラノサックス",
                "ソプラノサクソフォン",
            ],
        ),
    ),
    keyed(
        &["eb"],
        played(
            "Db3",
            "Bb6",
            0,
            &[
                "alto sax",
                "alto saxophone",
                "altsax",
                "altsaxophon",
                "alt saxophon",
                "sax alto",
                "sax contralto",
                "saxophone alto",
                "sassofono alto",
                "アルトサックス",
                "アルトサクソフォン",
            ],
        ),
    ),
    keyed(
        &["bb"],
        played(
            "Ab2",
            "F6",
            0,
            &[
                "tenor sax",
                "tenor saxophone",
                "tenorsax",
                "tenorsaxophon",
                "tenor saxophon",
                "sax tenor",
                "sax tenore",
                "saxophone tenor",
                "sassofono tenore",
                "テナーサックス",
                "テナーサクソフォン",
            ],
        ),
    ),
    keyed(
        &["eb"],
        played(
            "C2",
            "Bb5",
            0,
            &[
                "baritone sax",
                "baritone saxophone",
                "bari sax",
                "bari saxophone",
                "barisax",
                "baritonsax",
                "baritonsaxophon",
                "bariton saxophon",
                "sax baritone",
                "sax baritono",
                "sassofono baritono",
                "バリトンサックス",
                "バリトンサクソフォン",
            ],
        ),
    ),
    keyed(
        &["bb", "eb"],
        played(
            "C2",
            "F7",
            0,
            &[
                "sax",
                "saxophone",
                "saxophon",
                "saxofone",
                "sassofono",
                "サックス",
                "サクソフォン",
                "サクソフォーン",
            ],
        ),
    ),
    keyed(
        &["f"],
        played(
            "F1",
            "F5",
            0,
            &[
                "horn",
                "french horn",
                "waldhorn",
                "hörner",
                "corno",
                "corni",
                "cor",
                "ホルン",
            ],
        ),
    ),
    // In B flat or C.
    keyed(
        &["bb", "c"],
        played(
            "E2",
            "D6",
            0,
            &[
                "trumpet",
                "tromba",
                "trombe",
                "trompete",
                "trompeten",
                "trompette",
                "トランペット",
            ],
        ),
    ),
    keyed(
        &["bb"],
        played(
            "E3",
            "C6",
            0,
            &["cornet", "cornetta", "kornett", "コルネット"],
        ),
    ),
    // Tenor or bass.
    keyed(
        &["bb", "c"],
        played(
            "E1",
            "F5",
            0,
            &[
                "trombone",
                "tromboni",
                "posaune",
                "posaunen",
                "トロンボーン",
            ],
        ),
    ),
    keyed(
        &["bb", "c"],
        played(
            "G1",
            "F5",
            0,
            &["tenor trombone", "tenorposaune", "テナートロンボーン"],
        ),
    ),
    keyed(
        &["bb", "c"],
        played(
            "E1",
            "Bb4",
            0,
            &[
                "bass trombone",
                "bassposaune",
                "trombone basso",
                "バストロンボーン",
            ],
        ),
    ),
    keyed(
        &["bb", "c"],
        played(
            "Bb1",
            "F5",
            0,
            &["euphonium", "eufonio", "ユーフォニアム", "ユーフォニウム"],
        ),
    ),
    keyed(
        &["bb", "c", "eb", "f"],
        played("G0", "C5", 0, &["tuba", "テューバ", "チューバ"]),
    ),
    played(
        "G3",
        "A7",
        0,
        &[
            "violin",
            "violino",
            "violini",
            "violine",
            "violinen",
            "violon",
            "geige",
            "ヴァイオリン",
            "バイオリン",
        ],
    ),
    played(
        "C3",
        "E6",
        0,
        &[
            "viola",
            "viole",
            "bratsche",
            "bratschen",
            "ヴィオラ",
            "ビオラ",
        ],
    ),
    played(
        "C2",
        "C6",
        0,
        &[
            "cello",
            "celli",
            "violoncello",
            "violoncelli",
            "violoncelle",
            "チェロ",
        ],
    ),
    played(
        "B0",
        "C4",
        -1,
        &[
            "double bass",
            "string bass",
            "upright bass",
            "contrabass",
            "contrabbasso",
            "contrabbassi",
            "contrebasse",
            "kontrabass",
            "kontrabaß",
            "kontrabässe",
            "コントラバス",
            "ウッドベース",
            "弦バス",
        ],
    ),
    // A double bass or an acoustic bass guitar.
    played("B0", "E4", -1, &["acoustic bass"]),
    played(
        "B0",
        "E4",
        -1,
        &[
            "bass guitar",
            "electric bass",
            "e bass",
            "bassgitarre",
            "bass gitarre",
            "ベースギター",
            "エレキベース",
            "エレクトリックベース",
        ],
    ),
    played("B0", "G#7", 0, &["harp", "arpa", "harfe", "ハープ"]),
    // How high it goes is the player's, and the electric guitar is another
    // instrument with no range given.
    Instrument {
        high: None,
        ..played(
            "E2",
            "E5",
            -1,
            &[
                "guitar",
                "acoustic guitar",
                "classical guitar",
                "chitarra",
                "gitarre",
                "ギター",
                "アコースティックギター",
                "クラシックギター",
            ],
        )
    },
    played("G3", "C6", 0, &["ukulele", "ウクレレ"]),
    played(
        "G3",
        "B6",
        0,
        &["mandolin", "mandoline", "mandolino", "マンドリン"],
    ),
    played(
        "A0",
        "C8",
        0,
        &[
            "piano",
            "pianoforte",
            "grand piano",
            "klavier",
            "ピアノ",
            "アコースティックピアノ",
            "グランドピアノ",
        ],
    ),
    played("C4", "C8", 1, &["celesta", "celeste", "チェレスタ"]),
    played(
        "F1",
        "F6",
        0,
        &[
            "harpsichord",
            "cembalo",
            "clavicembalo",
            "clavecin",
            "チェンバロ",
            "ハープシコード",
        ],
    ),
    played(
        "G5",
        "C8",
        2,
        &["glockenspiel", "グロッケン", "グロッケンシュピール"],
    ),
    played(
        "F3",
        "F6",
        0,
        &[
            "vibraphone",
            "vibraphon",
            "vibrafono",
            "vibes",
            "ヴィブラフォン",
            "ビブラフォン",
        ],
    ),
    played("C2", "C7", 0, &["marimba", "マリンバ"]),
    played(
        "F4",
        "C8",
        1,
        &["xylophone", "xylophon", "xilofono", "シロフォン", "木琴"],
    ),
    played(
        "C4",
        "G5",
        0,
        &[
            "tubular bell",
            "chimes",
            "campane",
            "röhrenglocken",
            "チューブラーベル",
            "チューブラベル",
        ],
    ),
    played(
        "D2",
        "C4",
        0,
        &[
            "timpani",
            "timpano",
            "kettledrum",
            "kettle drum",
            "pauke",
            "pauken",
            "ティンパニ",
        ],
    ),
    sung(
        "Ab3",
        "Eb6",
        0,
        &["soprano", "soprani", "sopran", "ソプラノ"],
    ),
    sung(
        "F3",
        "F#5",
        0,
        &["alto", "alti", "alt", "contralto", "アルト"],
    ),
    sung(
        "C3",
        "C5",
        -1,
        &["tenor", "tenore", "tenori", "テノール", "テナー"],
    ),
    sung("Bb1", "F4", 0, &["bass", "basso", "bassi", "バス"]),
];

/// The instruments the part at a time plays, by its name.
pub(crate) struct Range {
    /// The part's name, on one line.
    name: String,
    instruments: Vec<&'static Instrument>,
}

impl Range {
    /// `None` where the name does not say for certain what the part can play,
    /// or the part changes to something else on the way.
    pub(crate) fn of(score: &Score, part: usize) -> Option<Self> {
        let name = part_name(score, part);
        let instruments = instruments(&name)?;
        let events = || {
            score.parts[part]
                .staves
                .iter()
                .flat_map(|staff| &staff.measures)
                .flat_map(|measure| &measure.voices)
                .flat_map(|voice| &voice.events)
        };
        let lyrics = || {
            events().any(|event| matches!(event, Event::Chord(chord) if !chord.lyrics.is_empty()))
        };
        if instruments.iter().any(|instrument| instrument.sung) && !lyrics() {
            return None;
        }
        let changes = events()
            .flat_map(Event::directions)
            .any(|direction| match &direction.kind {
                DirectionKind::Words { text, .. } => changes(text, &instruments),
                _ => false,
            });
        if changes {
            return None;
        }
        Some(Self {
            name: name.split_whitespace().collect::<Vec<_>>().join(" "),
            instruments,
        })
    }

    /// Whether a sounding MIDI note is below the range (`true`) or above it.
    /// `octave_stated` says that the file itself puts the part's written notes
    /// an octave or more from how they sound.
    pub(crate) fn misses(&self, midi: i32, octave_stated: bool) -> Option<bool> {
        let unsaid = |instrument: &Instrument| match octave_stated {
            true => 0,
            false => 12 * i32::from(instrument.octaves),
        };
        let below = self
            .instruments
            .iter()
            .all(|instrument| midi < number(instrument.low) - unsaid(instrument).max(0));
        let above = self.instruments.iter().all(|instrument| {
            instrument
                .high
                .is_some_and(|high| midi > number(high) - unsaid(instrument).min(0))
        });
        (below || above).then_some(below)
    }

    /// As `Flute (B3 to D7)`.
    pub(crate) fn said(&self) -> String {
        let instruments = self.instruments.iter();
        let low = instruments
            .clone()
            .map(|instrument| instrument.low)
            .min_by_key(|low| number(low))
            .unwrap_or_default();
        let high = instruments
            .map(|instrument| instrument.high)
            .collect::<Option<Vec<_>>>()
            .and_then(|highs| highs.into_iter().max_by_key(|high| number(high)));
        match high {
            Some(high) => format!("{} ({low} to {high})", self.name),
            None => format!("{} ({low} and up)", self.name),
        }
    }
}

/// The MIDI number of a note of the table, such as `Bb3`.
fn number(note: &str) -> i32 {
    let mut chars = note.chars();
    let step = match chars.next() {
        Some('C') => 0,
        Some('D') => 2,
        Some('E') => 4,
        Some('F') => 5,
        Some('G') => 7,
        Some('A') => 9,
        _ => 11,
    };
    let rest = chars.as_str();
    let (alter, octave) = match rest.strip_prefix('#') {
        Some(octave) => (1, octave),
        None => match rest.strip_prefix('b') {
            Some(octave) => (-1, octave),
            None => (0, rest),
        },
    };
    let octave: i32 = octave.parse().expect("a note of the table has an octave");
    12 * (octave + 1) + step + alter
}

/// The words of a name or a text, part by part where it lists several things.
fn segments(text: &str) -> Vec<Vec<String>> {
    // The signs separate words, and would be lost with the punctuation.
    let text = text.replace('♭', " flat ").replace('♯', " sharp ");
    text.split([
        '/', '&', '+', ',', ';', '(', ')', '|', '、', '／', '＆', '＋', '，', '；', '（', '）',
    ])
    .flat_map(|listed| {
        name_words(listed)
            .split(|word| matches!(word.as_str(), "and" | "or" | "und" | "oder" | "et"))
            .map(<[String]>::to_vec)
            .collect::<Vec<_>>()
    })
    .collect()
}

/// The longest term that `words` start with: how many words it takes, and its
/// instrument.
fn leading(words: &[String]) -> Option<(usize, &'static Instrument)> {
    (1..=words.len().min(4)).rev().find_map(|count| {
        let spaced = words[..count].join(" ");
        // A Japanese name may be written with spaces or dots in it.
        let closed = words[..count].concat();
        let is = |term: &str| {
            spaced
                .strip_prefix(term)
                .is_some_and(|end| matches!(end, "" | "s" | "es"))
                || !term.is_ascii() && closed == term
        };
        INSTRUMENTS
            .iter()
            .find(|instrument| instrument.terms.iter().any(|term| is(term)))
            .map(|instrument| (count, instrument))
    })
}

/// The key that `word` names, with how many words it takes: "b", "flat" is B
/// flat, and so is a lone "b", as German writes it.
fn key(word: &str, next: &str) -> Option<(usize, &'static str)> {
    // A key no instrument of the table is in still has to be read as one.
    const OTHER: &str = "other";
    let natural = match word {
        "c" | "do" | "ut" => "c",
        "d" | "re" | "ré" => "d",
        "e" | "mi" => "e",
        "f" | "fa" => "f",
        "g" | "sol" => "g",
        "a" | "la" => "a",
        "b" | "si" => "b",
        "h" => OTHER,
        "bb" | "sib" => return Some((1, "bb")),
        "eb" | "es" | "mib" => return Some((1, "eb")),
        "ab" | "as" => return Some((1, OTHER)),
        _ => return None,
    };
    Some(match next {
        "flat" | "bemol" | "bémol" | "bemolle" => match natural {
            "b" => (2, "bb"),
            "e" => (2, "eb"),
            _ => (2, OTHER),
        },
        "sharp" => (2, OTHER),
        _ if word == "b" => (1, "bb"),
        _ if word == "si" => (1, OTHER),
        _ => (1, natural),
    })
}

/// How many words at the start of `words` say nothing about which instrument is
/// meant, the player's number or the key it is in, and that key.
fn filler(words: &[String], after_the_instrument: bool) -> (usize, Option<&'static str>) {
    let word = |index: usize| words.get(index).map_or("", String::as_str);
    let keyed = |at: usize| {
        key(word(at), word(at + 1)).map_or((0, None), |(taken, key)| (at + taken, Some(key)))
    };
    let letter = |word: &str| matches!(word, "a" | "b" | "c" | "d" | "e" | "f" | "g" | "h");
    let accidental = |word: &str| matches!(word, "flat" | "sharp" | "bemol" | "bémol" | "bemolle");
    match word(0) {
        "i" | "ii" | "iii" | "iv" | "v" | "vi" | "st" | "nd" | "rd" | "th" => (1, None),
        "solo" | "soli" | "part" | "player" | "opt" | "optional" | "concert" => (1, None),
        "第" | "ソロ" | "パート" | "bc" | "tc" => (1, None),
        "in" | "en" => keyed(1),
        "bb" | "eb" | "ab" | "es" => keyed(0),
        first if letter(first) && accidental(word(1)) => keyed(0),
        // Before the instrument, "a", "b", "e", "s" and "t" may be short for
        // another one, as in "A. Flute".
        "c" | "d" | "f" | "g" => keyed(0),
        first if after_the_instrument && letter(first) => keyed(0),
        _ => (0, None),
    }
}

/// The instruments a name lists, where every word of it is understood and any
/// key it states is one they are in.
fn instruments(name: &str) -> Option<Vec<&'static Instrument>> {
    let mut all: Vec<&'static Instrument> = Vec::new();
    // Keys listed apart from an instrument, as in "Clarinet (in A)".
    let mut apart = Vec::new();
    for words in segments(name) {
        let mut here: Vec<&Instrument> = Vec::new();
        let mut keys = Vec::new();
        let mut rest = words.as_slice();
        while !rest.is_empty() {
            let taken = match leading(rest) {
                Some((taken, instrument)) => {
                    here.push(instrument);
                    taken
                }
                None => {
                    let (taken, key) = filler(rest, !here.is_empty());
                    keys.extend(key);
                    taken
                }
            };
            if taken == 0 {
                return None;
            }
            rest = &rest[taken..];
        }
        // Two names side by side are one instrument of a kind not listed, such
        // as "Alto Clarinet", unless they are voices that share a staff.
        if here.len() > 1 && !here.iter().all(|instrument| instrument.sung) {
            return None;
        }
        if here.is_empty() {
            apart.append(&mut keys);
        }
        if here
            .iter()
            .any(|instrument| keys.iter().any(|key| !instrument.keys.contains(key)))
        {
            return None;
        }
        all.extend(here);
    }
    let held = |key: &&str| all.iter().any(|instrument| instrument.keys.contains(key));
    (!all.is_empty() && apart.iter().all(held)).then_some(all)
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
fn changes(text: &str, instruments: &[&Instrument]) -> bool {
    let another = |found: &Instrument| !instruments.iter().any(|own| std::ptr::eq(*own, found));
    segments(text).iter().any(|words| {
        let to = words.first().is_some_and(|word| word == "to")
            && words.get(1).is_none_or(|word| word != "coda");
        let closed = words.concat();
        // Japanese has no spaces to find a name between.
        let japanese = ["持ち替え", "持替", "調弦", "ハーモニクス"]
            .iter()
            .any(|term| closed.contains(term))
            || INSTRUMENTS
                .iter()
                .filter(|found| another(found))
                .flat_map(|found| found.terms)
                .any(|term| !term.is_ascii() && closed.contains(term));
        let mut rest = words.as_slice();
        let mut named = false;
        while !rest.is_empty() {
            let found = leading(rest);
            named |= found.is_some_and(|(_, found)| another(found));
            rest = &rest[found.map_or(1, |(taken, _)| taken)..];
        }
        to || japanese || named || words.iter().any(|word| CHANGES.contains(&word.as_str()))
    })
}

#[cfg(test)]
mod tests {
    use otofu_model::{Pitch, Step};

    use super::*;

    #[test]
    fn range_table_counts_as_the_model_does() {
        assert_eq!(number("C4"), Pitch::new(Step::C, 0, 4).midi_number());
        assert_eq!(number("Bb3"), Pitch::new(Step::B, -1, 3).midi_number());
        for instrument in INSTRUMENTS {
            let high = instrument.high.map_or(i32::MAX, number);
            assert!(number(instrument.low) < high, "{:?}", instrument.terms);
        }
    }
}
