//! Reading an instrument from a part's name.
//!
//! The widest ranges are of the sounding pitch (C4 is middle C), and the
//! widest that orchestralibrary.com's range table, chapter 26 of
//! dolmetsch.com's music theory or the Wikipedia article of the instrument
//! gives. An instrument none of them gives a range has none here.
//!
//! A name is read more strictly than for playback: every word of it has to be
//! understood. "Bass Flute" or "Basset Horn" sounds well enough as a flute or
//! a horn, but has notes a flute or a horn lacks.

use super::{Family, Instrument, NameLanguage};
use crate::Transpose;

/// Words that say the same, and what they may mean.
pub struct TermRow {
    /// The widest range, from the lowest note to the highest. The highest is
    /// `None` where the sources leave the top to the player, and the whole
    /// where they give none: the check of a part's notes passes over such a
    /// row as if it were not here.
    pub range: Option<(&'static str, Option<&'static str>)>,
    /// Octaves from a note as it is usually written to as it sounds. A file may
    /// leave that unsaid, and then both readings have to be out of range.
    pub octaves: i8,
    /// A voice, which its name means only where the part has lyrics: "Alto" may
    /// as well be a saxophone or a viola.
    pub sung: bool,
    /// Lower case. A plural in `s` or `es` is read too.
    pub words: &'static [&'static str],
    /// The keys a name may state for it, as [`key`] writes them. One in any
    /// other key is built larger or smaller than the sources' ranges are of.
    pub keys: &'static [&'static str],
    /// Which instruments the words stand for; the first where nothing else
    /// decides.
    pub means: &'static [Instrument],
}

const fn played(
    means: &'static [Instrument],
    low: &'static str,
    high: &'static str,
    octaves: i8,
    words: &'static [&'static str],
) -> TermRow {
    TermRow {
        range: Some((low, Some(high))),
        octaves,
        sung: false,
        words,
        keys: &["c"],
        means,
    }
}

const fn keyed(keys: &'static [&'static str], row: TermRow) -> TermRow {
    TermRow { keys, ..row }
}

const fn sung(
    means: &'static [Instrument],
    low: &'static str,
    high: &'static str,
    octaves: i8,
    words: &'static [&'static str],
) -> TermRow {
    TermRow {
        sung: true,
        keys: &[],
        ..played(means, low, high, octaves, words)
    }
}

/// Words with no range, which only tell which instrument a part is.
const fn unranged(means: &'static [Instrument], words: &'static [&'static str]) -> TermRow {
    TermRow {
        range: None,
        octaves: 0,
        sung: false,
        words,
        keys: &[],
        means,
    }
}

/// Where one term stands for several instruments, its range spans all of them.
static TERMS: &[TermRow] = {
    use Instrument::*;
    &[
        played(
            &[Piccolo],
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
            &[Flute],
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
                &[AltoFlute],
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
            &[SopranoRecorder],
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
                &[AltoRecorder],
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
        played(
            &[Oboe],
            "Bb3",
            "A6",
            0,
            &["oboe", "oboi", "hautbois", "オーボエ"],
        ),
        keyed(
            &["f"],
            played(
                &[EnglishHorn],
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
                &[ClarinetBFlat, ClarinetA, ClarinetEFlat],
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
                &[BassClarinet],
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
            played(
                &[ClarinetBFlat, BassClarinet],
                "Bb1",
                "Eb7",
                0,
                &["b clarinet", "b klarinette"],
            ),
        ),
        played(
            &[Bassoon],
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
            &[Contrabassoon],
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
        played(
            &[Contrabassoon],
            "Bb0",
            "Eb5",
            0,
            &["c bassoon", "c fagott"],
        ),
        keyed(
            &["bb"],
            played(
                &[SopranoSax],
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
                &[AltoSax],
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
                &[TenorSax],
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
                &[BaritoneSax],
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
                &[AltoSax, TenorSax, SopranoSax, BaritoneSax],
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
                &[Horn],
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
                &[TrumpetBFlat, TrumpetC],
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
                &[Cornet],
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
                &[Trombone],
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
                &[Trombone],
                "G1",
                "F5",
                0,
                &["tenor trombone", "tenorposaune", "テナートロンボーン"],
            ),
        ),
        keyed(
            &["bb", "c"],
            played(
                &[BassTrombone],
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
                &[Euphonium],
                "Bb1",
                "F5",
                0,
                &["euphonium", "eufonio", "ユーフォニアム", "ユーフォニウム"],
            ),
        ),
        keyed(
            &["bb", "c", "eb", "f"],
            played(&[Tuba], "G0", "C5", 0, &["tuba", "テューバ", "チューバ"]),
        ),
        played(
            &[Violin],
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
            &[Viola],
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
            &[Cello],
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
            &[DoubleBass],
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
        played(&[DoubleBass], "B0", "E4", -1, &["acoustic bass"]),
        played(
            &[ElectricBass],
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
        played(
            &[Harp],
            "B0",
            "G#7",
            0,
            &["harp", "arpa", "harfe", "ハープ"],
        ),
        // How high it goes is the player's, and the electric guitar is another
        // instrument with no range given.
        TermRow {
            range: Some(("E2", None)),
            ..played(
                &[Guitar],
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
        played(&[Ukulele], "G3", "C6", 0, &["ukulele", "ウクレレ"]),
        played(
            &[Mandolin],
            "G3",
            "B6",
            0,
            &["mandolin", "mandoline", "mandolino", "マンドリン"],
        ),
        played(
            &[Piano],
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
        played(
            &[Celesta],
            "C4",
            "C8",
            1,
            &["celesta", "celeste", "チェレスタ"],
        ),
        played(
            &[Harpsichord],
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
            &[Glockenspiel],
            "G5",
            "C8",
            2,
            &["glockenspiel", "グロッケン", "グロッケンシュピール"],
        ),
        played(
            &[Vibraphone],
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
        played(&[Marimba], "C2", "C7", 0, &["marimba", "マリンバ"]),
        played(
            &[Xylophone],
            "F4",
            "C8",
            1,
            &["xylophone", "xylophon", "xilofono", "シロフォン", "木琴"],
        ),
        played(
            &[TubularBells],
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
            &[Timpani],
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
            &[Soprano, SopranoSax],
            "Ab3",
            "Eb6",
            0,
            &["soprano", "soprani", "sopran", "ソプラノ"],
        ),
        sung(
            &[Alto, AltoSax],
            "F3",
            "F#5",
            0,
            &["alto", "alti", "alt", "contralto", "アルト"],
        ),
        sung(
            &[Tenor, TenorSax],
            "C3",
            "C5",
            -1,
            &["tenor", "tenore", "tenori", "テノール", "テナー"],
        ),
        sung(
            &[Bass, DoubleBass, ElectricBass],
            "Bb1",
            "F4",
            0,
            &["bass", "basso", "bassi", "バス"],
        ),
        unranged(
            &[Voice],
            &["voice", "vocal", "歌", "ボーカル", "ヴォーカル"],
        ),
        unranged(
            &[MezzoSoprano],
            &["mezzo soprano", "mezzosoprano", "mezzo", "メゾソプラノ"],
        ),
        unranged(
            &[Baritone, BaritoneSax, Euphonium],
            &["baritone", "bari", "bariton", "baritono", "バリトン"],
        ),
        // The clef after it marks the band's baritone horn, not a singer.
        unranged(
            &[Euphonium],
            &["baritone bc", "baritone tc", "baritone b c", "baritone t c"],
        ),
        unranged(
            &[Flugelhorn],
            &["flugelhorn", "flügelhorn", "flicorno", "フリューゲルホルン"],
        ),
        unranged(&[Organ], &["organ", "organo", "orgel", "オルガン"]),
        unranged(
            &[ElectricPiano],
            &["electric piano", "エレクトリックピアノ", "エレピ"],
        ),
        unranged(
            &[Synthesizer],
            &["synthesizer", "synth", "シンセサイザー", "シンセ"],
        ),
        unranged(
            &[ElectricGuitar],
            &[
                "electric guitar",
                "chitarra elettrica",
                "e gitarre",
                "エレキギター",
                "エレクトリックギター",
            ],
        ),
        unranged(
            &[Instrument::Percussion],
            &["percussion", "打楽器", "パーカッション"],
        ),
        unranged(
            &[DrumSet],
            &[
                "drum set",
                "drumset",
                "drum kit",
                "drum",
                "ドラム",
                "ドラムス",
                "ドラムセット",
            ],
        ),
    ]
};

/// Every row, for what has to look through all of their words.
pub fn terms() -> &'static [TermRow] {
    TERMS
}

/// The MIDI number of a note written as `Bb3` or `C#4`, for tables that are
/// set down by note name.
pub const fn note_number(note: &str) -> i32 {
    let bytes = note.as_bytes();
    let step = match bytes[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => panic!("a note of a table starts with its letter"),
    };
    let (alter, mut at) = match bytes[1] {
        b'#' => (1, 2),
        b'b' => (-1, 2),
        _ => (0, 1),
    };
    let mut octave = 0;
    while at < bytes.len() {
        assert!(
            bytes[at].is_ascii_digit(),
            "a note of a table ends in its octave"
        );
        octave = 10 * octave + (bytes[at] - b'0') as i32;
        at += 1;
    }
    12 * (octave + 1) + step + alter
}

/// The lower-case words of a text. Full-width Latin letters and spaces, as a
/// Japanese keyboard types them, are folded to plain ones; digits, accidentals
/// and punctuation separate words.
pub fn name_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        let c = match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        };
        if c.is_alphabetic() {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    words.extend((!word.is_empty()).then_some(word));
    words
}

/// Accidental signs as words, since they would be lost with the punctuation.
fn spelled_out(text: &str) -> String {
    text.replace('♭', " flat ").replace('♯', " sharp ")
}

/// The words of a name or a text, part by part where it lists several things.
pub fn segments(text: &str) -> Vec<Vec<String>> {
    spelled_out(text)
        .split([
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

/// The longest term of the rows `among` takes that `words` start with: how many
/// words it takes, and its row.
pub fn leading(words: &[String], among: fn(&TermRow) -> bool) -> Option<(usize, &'static TermRow)> {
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
        TERMS
            .iter()
            .filter(|row| among(row))
            .find(|row| row.words.iter().any(|term| is(term)))
            .map(|row| (count, row))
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

/// What a name lists.
pub struct Listed {
    pub rows: Vec<&'static TermRow>,
    /// Every key the name states.
    pub keys: Vec<&'static str>,
    /// Whether each of them is one that the instrument it stands beside is in.
    pub keys_fit: bool,
}

/// The instruments a name lists, by the rows `among` takes, where every word of
/// it is understood.
pub fn listed(name: &str, among: fn(&TermRow) -> bool) -> Option<Listed> {
    let mut all: Vec<&'static TermRow> = Vec::new();
    let mut stated = Vec::new();
    // Keys listed apart from an instrument, as in "Clarinet (in A)".
    let mut apart = Vec::new();
    let mut keys_fit = true;
    for words in segments(name) {
        let mut here: Vec<&TermRow> = Vec::new();
        let mut keys = Vec::new();
        let mut rest = words.as_slice();
        while !rest.is_empty() {
            let taken = match leading(rest, among) {
                Some((taken, row)) => {
                    here.push(row);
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
        if here.len() > 1 && !here.iter().all(|row| row.sung) {
            return None;
        }
        stated.extend(keys.iter().copied());
        if here.is_empty() {
            apart.append(&mut keys);
        }
        keys_fit &= here
            .iter()
            .all(|row| keys.iter().all(|key| row.keys.contains(key)));
        all.extend(here);
    }
    let held = |key: &&str| all.iter().any(|row| row.keys.contains(key));
    keys_fit &= apart.iter().all(held);
    (!all.is_empty()).then_some(Listed {
        rows: all,
        keys: stated,
        keys_fit,
    })
}

/// The key an instrument is in, as [`key`] writes it.
fn key_of(instrument: Instrument) -> &'static str {
    let transpose = instrument.row().transpose.unwrap_or_default();
    match transpose.chromatic.rem_euclid(12) {
        3 => "eb",
        5 => "f",
        7 => "g",
        9 => "a",
        10 => "bb",
        _ => "c",
    }
}

/// Which of the instruments a row stands for is meant.
fn pick(row: &TermRow, keys: &[&str], transpose: Option<Transpose>) -> Instrument {
    let in_key: Vec<Instrument> = row
        .means
        .iter()
        .copied()
        .filter(|instrument| keys.contains(&key_of(*instrument)))
        .collect();
    let among = if in_key.is_empty() {
        row.means
    } else {
        &in_key
    };
    among
        .iter()
        .copied()
        .find(|instrument| Transpose::between(instrument.row().transpose, transpose).is_none())
        .unwrap_or(among[0])
}

/// A name as it is compared with a name of the table: without its signs, its
/// spaces and the player's number after it.
fn closed(name: &str) -> String {
    let mut words = name_words(&spelled_out(name));
    while words.len() > 1
        && words
            .last()
            .is_some_and(|word| matches!(word.as_str(), "i" | "ii" | "iii" | "iv" | "v" | "vi"))
    {
        words.pop();
    }
    words.concat()
}

/// The instrument a part's name says: see [`Instrument::from_name`].
pub(super) fn read(name: &str, transpose: Option<Transpose>) -> Option<Instrument> {
    let by_words = listed(name, |_| true).and_then(|listed| {
        let mut picked = listed
            .rows
            .iter()
            .map(|row| pick(row, &listed.keys, transpose));
        let first = picked.next()?;
        picked.all(|other| other == first).then_some(first)
    });
    // Not every name of the table is in the words read, which also decide what
    // the check of a part's notes understands: "Chitarra elettrica" is found
    // as a whole.
    by_words.or_else(|| {
        let name = closed(name);
        Instrument::all()
            .iter()
            .filter(|row| row.family != Family::Staves)
            .find(|row| row.names.iter().any(|own| closed(own) == name))
            .map(|row| row.instrument)
    })
}

fn is_japanese(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}')
}

/// Words as a search compares them: hiragana as katakana, and a flat sign as
/// the "b" typed for it.
fn searched(text: &str) -> Vec<String> {
    name_words(&text.replace('♭', "b"))
        .iter()
        .map(|word| {
            word.chars()
                .map(|c| match c {
                    '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
                    _ => c,
                })
                .collect()
        })
        .collect()
}

/// Where the words of a search are in a text: `Some(false)` at its start,
/// `Some(true)` at that of a later word.
fn placed_in(text: &str, query: &[String]) -> Option<bool> {
    let words = searched(text);
    // Japanese has no spaces to tell where a word starts.
    let at = if query.iter().any(|word| word.chars().any(is_japanese)) {
        words.concat().find(&query.concat())?
    } else {
        words.windows(query.len()).position(|window| {
            window
                .iter()
                .zip(query)
                .all(|(word, start)| word.starts_with(start.as_str()))
        })?
    };
    Some(at > 0)
}

/// See [`Instrument::search`].
pub(super) fn search(text: &str) -> Vec<Instrument> {
    let query = searched(text);
    let found = |candidate: &str| placed_in(candidate, &query).is_some();
    Instrument::all()
        .iter()
        .filter(|row| {
            query.is_empty()
                || row.names.iter().chain(&row.short).any(|name| found(name))
                || TERMS
                    .iter()
                    .filter(|terms| terms.means.contains(&row.instrument))
                    .flat_map(|terms| terms.words)
                    .any(|term| found(term))
        })
        .map(|row| row.instrument)
        .collect()
}

/// A full name of the table without the key it states: "Clarinet in B♭" and
/// "B♭クラリネット" name the clarinet.
fn keyless(name: &str) -> &str {
    let name = name.split(" in ").next().unwrap_or(name);
    // Japanese has the key in front, "C管" or "B♭".
    let rest =
        name.trim_start_matches(|c: char| c.is_ascii_uppercase() || matches!(c, '♭' | '♯' | '管'));
    match rest.starts_with(is_japanese) {
        true => rest,
        false => name,
    }
}

/// See [`Instrument::best_match`].
pub(super) fn best_match(text: &str, language: NameLanguage) -> Option<Instrument> {
    let query = searched(text);
    if query.is_empty() {
        return None;
    }
    let found = search(text);
    // Read as for a part in B flat, which is the usual clarinet and trumpet: one
    // without a transposition would be the trumpet in C.
    let usual = Instrument::TrumpetBFlat.row().transpose;
    let best = found
        .iter()
        .flat_map(|&instrument| {
            let query = &query;
            NameLanguage::ALL.into_iter().filter_map(move |each| {
                // Full names only: "Cel." would make "cel" the celesta.
                let name = instrument.row().name(each);
                let bare = keyless(name);
                let (keyed, later) = match placed_in(bare, query) {
                    Some(later) => (false, later),
                    // The text says the key too.
                    None => (true, placed_in(name, query)?),
                };
                let rank = (
                    keyed,
                    each != language,
                    each != NameLanguage::English,
                    later,
                    searched(bare).join(" ").chars().count(),
                    // Of those that share a name, the one it is read as.
                    read(bare, usual) != Some(instrument),
                );
                Some((rank, instrument))
            })
        })
        .min_by_key(|&(rank, _)| rank)
        .map(|(_, instrument)| instrument);
    // A word that no name has, such as "vc".
    best.or_else(|| read(text, usual).filter(|read| found.contains(read)))
        .or_else(|| found.first().copied())
}
