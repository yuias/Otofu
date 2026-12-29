//! The instruments a part can be: what each is called in every language names
//! are put into a score in, how it is written and what plays it.
//!
//! The comfortable ranges are Otofu's own. [`names`] holds the widest ones,
//! beside the words an instrument is read by.

pub mod names;

use serde::{Deserialize, Serialize};

pub use names::name_words;
use names::note_number;

use crate::{Clef, ClefShape, Transpose};

/// Declared in the order of a full score, which is the order of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Instrument {
    Piccolo,
    Flute,
    AltoFlute,
    SopranoRecorder,
    AltoRecorder,
    Oboe,
    EnglishHorn,
    ClarinetEFlat,
    ClarinetBFlat,
    ClarinetA,
    BassClarinet,
    Bassoon,
    Contrabassoon,
    SopranoSax,
    AltoSax,
    TenorSax,
    BaritoneSax,
    Horn,
    TrumpetBFlat,
    TrumpetC,
    Cornet,
    Flugelhorn,
    Trombone,
    BassTrombone,
    Euphonium,
    Tuba,
    Timpani,
    Glockenspiel,
    Xylophone,
    Vibraphone,
    Marimba,
    TubularBells,
    Percussion,
    DrumSet,
    Harp,
    /// Two staves, which the engraver braces because they are one part.
    #[default]
    Piano,
    Celesta,
    Harpsichord,
    Organ,
    ElectricPiano,
    Synthesizer,
    Guitar,
    ElectricGuitar,
    ElectricBass,
    Ukulele,
    Mandolin,
    Voice,
    Soprano,
    MezzoSoprano,
    Alto,
    Tenor,
    Baritone,
    Bass,
    Violin,
    Viola,
    Cello,
    DoubleBass,
    /// A staff for no instrument in particular. A choice only: a part made
    /// from it holds no instrument.
    TrebleStaff,
    /// See [`Instrument::TrebleStaff`].
    BassStaff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Woodwinds,
    Saxophones,
    Brass,
    Percussion,
    Keyboards,
    Plucked,
    Voices,
    Strings,
    Staves,
}

impl Family {
    /// In English and Japanese, the languages of the interface, for the heading
    /// of its instruments in a list.
    pub fn names(self) -> [&'static str; 2] {
        match self {
            Self::Woodwinds => ["Woodwinds", "木管楽器"],
            Self::Saxophones => ["Saxophones", "サックス"],
            Self::Brass => ["Brass", "金管楽器"],
            Self::Percussion => ["Percussion", "打楽器"],
            Self::Keyboards => ["Keyboards", "鍵盤楽器"],
            Self::Plucked => ["Plucked Strings", "撥弦楽器"],
            Self::Voices => ["Voices", "声楽"],
            Self::Strings => ["Strings", "弦楽器"],
            Self::Staves => ["Staves", "譜表"],
        }
    }
}

/// A language that names are written into a score in, whatever the language
/// of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NameLanguage {
    English,
    Japanese,
    /// The one most used in scores.
    Italian,
}

impl NameLanguage {
    pub const ALL: [Self; 3] = [Self::English, Self::Japanese, Self::Italian];
}

/// From this many parts on, a score is ordered and bracketed as a full score.
pub const FULL_SCORE_PARTS: usize = 10;

/// One instrument of the table.
#[derive(Debug)]
pub struct Row {
    pub instrument: Instrument,
    pub family: Family,
    /// By [`NameLanguage`].
    pub names: [&'static str; NameLanguage::ALL.len()],
    /// By [`NameLanguage`]; empty for the plain staves, whose parts are not
    /// named.
    pub short: [&'static str; NameLanguage::ALL.len()],
    /// One for each staff, top to bottom.
    pub clefs: &'static [Clef],
    /// From written to sounding.
    pub transpose: Option<Transpose>,
    /// General MIDI, from 0. `None` for drums.
    pub program: Option<u8>,
    /// Sounding MIDI keys a player is comfortable with. `None` leaves notes
    /// where they are.
    pub range: Option<(u8, u8)>,
    /// MusicXML's name for the sound, from its list of standard sounds.
    pub sound_id: Option<&'static str>,
}

impl Row {
    pub fn name(&self, language: NameLanguage) -> &'static str {
        self.names[language as usize]
    }

    pub fn short_name(&self, language: NameLanguage) -> &'static str {
        self.short[language as usize]
    }
}

impl Instrument {
    /// Whether it is of drums, which are read in a percussion clef and sound
    /// whatever the key is.
    pub fn is_drums(self) -> bool {
        self.row().clefs.iter().any(|clef| clef.is_percussion())
    }

    pub fn row(self) -> &'static Row {
        &TABLE[self as usize]
    }

    /// The table, in the order of a full score.
    pub fn all() -> &'static [Row] {
        &TABLE
    }

    pub fn clefs(self) -> Vec<Clef> {
        self.row().clefs.to_vec()
    }

    /// The instrument a part's name says, where `transpose` is the part's. It
    /// decides between those one word stands for, when the name states no key.
    /// `None` where a word is not understood or the name lists several.
    pub fn from_name(name: &str, transpose: Option<Transpose>) -> Option<Self> {
        names::read(name, transpose)
    }

    /// What a search field finds, in the order of the table; all of them for a
    /// text with no letters. Latin text is found at the start of a word,
    /// Japanese anywhere, in the names of every language, the short names and
    /// the words an instrument is read by.
    pub fn search(text: &str) -> Vec<Self> {
        names::search(text)
    }

    /// The one of [`Instrument::search`] to have chosen before the user picks,
    /// by its full names: those in `language`, that of the interface, before
    /// the English ones before the rest; a name that starts with the text before
    /// one that has it at a later word; then the shortest, and of those that
    /// differ in their key alone the one the bare name is read as for a part in
    /// B flat. Where no name has the text, the one the text is read as, else the
    /// first found. `None` for a text with no letters.
    pub fn best_match(text: &str, language: NameLanguage) -> Option<Self> {
        names::best_match(text, language)
    }

    /// `name` with the number that tells a player from the others of the
    /// instrument, which is Roman for violins.
    pub fn numbered(self, name: &str, number: usize) -> String {
        if self != Self::Violin {
            return format!("{name} {number}");
        }
        let mut roman = String::new();
        let mut left = number;
        for (value, sign) in [(10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
            while left >= value {
                roman.push_str(sign);
                left -= value;
            }
        }
        format!("{name} {roman}")
    }

    /// The languages in which `text` is exactly the table's name of the
    /// instrument, or with `short` its short name, with a player's number after
    /// it or without; each with that name without the number. Unlike
    /// [`Instrument::from_name`] it forgives nothing, so that what a file or a
    /// person wrote otherwise is told apart.
    pub fn exact_names(
        self,
        text: &str,
        short: bool,
    ) -> impl Iterator<Item = (NameLanguage, &'static str)> {
        let row = self.row();
        let names = if short { &row.short } else { &row.names };
        NameLanguage::ALL
            .into_iter()
            .zip(names.iter().copied())
            .filter(move |&(_, name)| {
                row.family != Family::Staves
                    && text.strip_prefix(name).is_some_and(|rest| {
                        rest.is_empty()
                            || (1..100).any(|number| self.numbered(name, number) == text)
                    })
            })
    }

    /// Where a part of the instrument stands among others: in chamber music
    /// with `small`, else in a full score, which the table is in the order of.
    fn rank(self, small: bool) -> (u8, usize) {
        let section = match self.row().family {
            _ if !small => 0,
            Family::Voices => 0,
            Family::Woodwinds => 1,
            Family::Saxophones => 2,
            Family::Brass => 3,
            Family::Strings => 4,
            Family::Plucked if self != Self::ElectricBass => 5,
            Family::Keyboards => 6,
            Family::Plucked => 7,
            Family::Percussion | Family::Staves => 8,
        };
        (section, self as usize)
    }
}

/// Players that a new score can be made for.
#[derive(Debug)]
pub struct Ensemble {
    /// In English and Japanese, the languages of the interface.
    pub names: [&'static str; 2],
    /// From the top, in the order they are printed in.
    pub instruments: &'static [Instrument],
}

impl Ensemble {
    /// Every ensemble offered, the one a new score starts as first.
    pub fn all() -> &'static [Ensemble] {
        &ENSEMBLES
    }
}

static ENSEMBLES: [Ensemble; 13] = {
    use Instrument::*;
    const fn of(names: [&'static str; 2], instruments: &'static [Instrument]) -> Ensemble {
        Ensemble { names, instruments }
    }
    [
        of(["Piano", "ピアノ"], &[Piano]),
        of(["Voice and Piano", "歌とピアノ"], &[Voice, Piano]),
        of(["Flute and Piano", "フルートとピアノ"], &[Flute, Piano]),
        of(
            ["String Quartet", "弦楽四重奏"],
            &[Violin, Violin, Viola, Cello],
        ),
        of(["Piano Trio", "ピアノ三重奏"], &[Violin, Cello, Piano]),
        of(
            ["Wind Quintet", "木管五重奏"],
            &[Flute, Oboe, ClarinetBFlat, Horn, Bassoon],
        ),
        of(
            ["Brass Quintet", "金管五重奏"],
            &[TrumpetBFlat, TrumpetBFlat, Horn, Trombone, Tuba],
        ),
        of(
            ["Choir (SATB)", "混声四部合唱"],
            &[Soprano, Alto, Tenor, Bass],
        ),
        of(
            ["Choir and Piano", "合唱とピアノ"],
            &[Soprano, Alto, Tenor, Bass, Piano],
        ),
        of(
            ["Pop Band", "ポップバンド"],
            &[Voice, ElectricGuitar, Piano, ElectricBass, DrumSet],
        ),
        of(
            ["Jazz Band", "ジャズバンド"],
            &[
                AltoSax,
                AltoSax,
                TenorSax,
                TenorSax,
                BaritoneSax,
                TrumpetBFlat,
                TrumpetBFlat,
                TrumpetBFlat,
                TrumpetBFlat,
                Trombone,
                Trombone,
                Trombone,
                Trombone,
                Guitar,
                Piano,
                DoubleBass,
                DrumSet,
            ],
        ),
        of(
            ["Concert Band", "吹奏楽"],
            &[
                Piccolo,
                Flute,
                Flute,
                Oboe,
                Bassoon,
                ClarinetBFlat,
                ClarinetBFlat,
                ClarinetBFlat,
                BassClarinet,
                AltoSax,
                AltoSax,
                TenorSax,
                BaritoneSax,
                TrumpetBFlat,
                TrumpetBFlat,
                TrumpetBFlat,
                Horn,
                Horn,
                Trombone,
                Trombone,
                Trombone,
                Euphonium,
                Tuba,
                Timpani,
                Glockenspiel,
                Instrument::Percussion,
                Instrument::Percussion,
            ],
        ),
        of(
            ["Orchestra", "オーケストラ"],
            &[
                Flute,
                Flute,
                Oboe,
                Oboe,
                ClarinetBFlat,
                ClarinetBFlat,
                Bassoon,
                Bassoon,
                Horn,
                Horn,
                TrumpetBFlat,
                TrumpetBFlat,
                Trombone,
                Trombone,
                BassTrombone,
                Tuba,
                Timpani,
                Instrument::Percussion,
                Harp,
                Violin,
                Violin,
                Viola,
                Cello,
                DoubleBass,
            ],
        ),
    ]
};

/// Where among parts that play `held`, from the top, one more that plays `new`
/// goes: after the last that ranks no later, in the order the parts stand in.
/// Parts without an instrument are passed over. Where they stand in both
/// orders, a score that stays small is read as chamber music. `None` where they
/// stand in neither, or where nothing tells: `new` or every part is without an
/// instrument.
pub fn placed(held: &[Option<Instrument>], new: Instrument) -> Option<usize> {
    let told = |instrument: &Instrument| instrument.row().family != Family::Staves;
    let ranked: Vec<(usize, Instrument)> = held
        .iter()
        .enumerate()
        .filter_map(|(at, instrument)| Some((at, instrument.filter(told)?)))
        .collect();
    if !told(&new) || ranked.is_empty() && !held.is_empty() {
        return None;
    }
    let stands = |small| {
        ranked
            .windows(2)
            .all(|pair| pair[0].1.rank(small) <= pair[1].1.rank(small))
    };
    let small = match (stands(true), stands(false)) {
        (true, true) => held.len() + 1 < FULL_SCORE_PARTS,
        (true, false) => true,
        (false, true) => false,
        (false, false) => return None,
    };
    let rank = new.rank(small);
    let before = ranked
        .iter()
        .rfind(|(_, instrument)| instrument.rank(small) <= rank);
    Some(match before {
        Some(&(at, _)) => at + 1,
        // Above the first that ranks later, and below what is passed over.
        None => ranked.first().map_or(0, |&(at, _)| at),
    })
}

const fn transposed(chromatic: i8, diatonic: i8, octave_change: i8) -> Option<Transpose> {
    Some(Transpose {
        chromatic,
        diatonic,
        octave_change,
    })
}

const OCTAVE_UP: Option<Transpose> = transposed(0, 0, 1);
const TWO_OCTAVES_UP: Option<Transpose> = transposed(0, 0, 2);
const OCTAVE_DOWN: Option<Transpose> = transposed(0, 0, -1);
const FOURTH_DOWN: Option<Transpose> = transposed(-5, -3, 0);
const FIFTH_DOWN: Option<Transpose> = transposed(-7, -4, 0);
const IN_E_FLAT_ABOVE: Option<Transpose> = transposed(3, 2, 0);
const IN_B_FLAT: Option<Transpose> = transposed(-2, -1, 0);
const IN_A: Option<Transpose> = transposed(-3, -2, 0);
const NINTH_DOWN: Option<Transpose> = transposed(-2, -1, -1);
const SIXTH_DOWN: Option<Transpose> = transposed(-9, -5, 0);
const THIRTEENTH_DOWN: Option<Transpose> = transposed(-9, -5, -1);

const TREBLE: &[Clef] = &[Clef::TREBLE];
const TREBLE_8VB: &[Clef] = &[Clef {
    shape: ClefShape::G,
    line: 2,
    octave_change: -1,
}];
const ALTO: &[Clef] = &[Clef::ALTO];
const BASS: &[Clef] = &[Clef::BASS];
const DRUMS: &[Clef] = &[Clef::PERCUSSION];
const GRAND: &[Clef] = &[Clef::TREBLE, Clef::BASS];
const ORGAN: &[Clef] = &[Clef::TREBLE, Clef::BASS, Clef::BASS];

const fn comfortable(low: &str, high: &str) -> Option<(u8, u8)> {
    Some((note_number(low) as u8, note_number(high) as u8))
}

/// `names` and `short` are in the order of [`NameLanguage`]; Japanese
/// editions print the Latin short names, so `short` leaves it out.
#[allow(clippy::too_many_arguments)]
const fn row(
    instrument: Instrument,
    family: Family,
    names: [&'static str; 3],
    short: [&'static str; 2],
    clefs: &'static [Clef],
    transpose: Option<Transpose>,
    program: Option<u8>,
    range: Option<(u8, u8)>,
    sound_id: Option<&'static str>,
) -> Row {
    let [latin, italian] = short;
    Row {
        instrument,
        family,
        names,
        short: [latin, latin, italian],
        clefs,
        transpose,
        program,
        range,
        sound_id,
    }
}

static TABLE: [Row; Instrument::BassStaff as usize + 1] = {
    use Family::Percussion as Struck;
    use Family::{Brass, Keyboards, Plucked, Saxophones, Staves, Strings, Voices, Woodwinds};
    use Instrument::*;
    [
        row(
            Piccolo,
            Woodwinds,
            ["Piccolo", "ピッコロ", "Ottavino"],
            ["Picc.", "Ott."],
            TREBLE,
            OCTAVE_UP,
            Some(72),
            comfortable("D5", "A7"),
            Some("wind.flutes.flute.piccolo"),
        ),
        row(
            Flute,
            Woodwinds,
            ["Flute", "フルート", "Flauto"],
            ["Fl.", "Fl."],
            TREBLE,
            None,
            Some(73),
            comfortable("C4", "G6"),
            Some("wind.flutes.flute"),
        ),
        row(
            AltoFlute,
            Woodwinds,
            ["Alto Flute", "アルトフルート", "Flauto contralto"],
            ["A. Fl.", "Fl. c."],
            TREBLE,
            FOURTH_DOWN,
            Some(73),
            comfortable("G3", "C6"),
            Some("wind.flutes.flute.alto"),
        ),
        row(
            SopranoRecorder,
            Woodwinds,
            [
                "Soprano Recorder",
                "ソプラノリコーダー",
                "Flauto dolce soprano",
            ],
            ["S. Rec.", "Fl. d. s."],
            TREBLE,
            OCTAVE_UP,
            Some(74),
            comfortable("C5", "A6"),
            Some("wind.flutes.recorder.soprano"),
        ),
        row(
            AltoRecorder,
            Woodwinds,
            [
                "Alto Recorder",
                "アルトリコーダー",
                "Flauto dolce contralto",
            ],
            ["A. Rec.", "Fl. d. c."],
            TREBLE,
            None,
            Some(74),
            comfortable("F4", "D6"),
            Some("wind.flutes.recorder.alto"),
        ),
        row(
            Oboe,
            Woodwinds,
            ["Oboe", "オーボエ", "Oboe"],
            ["Ob.", "Ob."],
            TREBLE,
            None,
            Some(68),
            comfortable("Bb3", "D6"),
            Some("wind.reed.oboe"),
        ),
        row(
            EnglishHorn,
            Woodwinds,
            ["English Horn", "イングリッシュホルン", "Corno inglese"],
            ["E. Hn.", "C. ingl."],
            TREBLE,
            FIFTH_DOWN,
            Some(69),
            comfortable("E3", "A5"),
            Some("wind.reed.english-horn"),
        ),
        row(
            ClarinetEFlat,
            Woodwinds,
            ["Clarinet in E♭", "E♭クラリネット", "Clarinetto in Mi♭"],
            ["E♭ Cl.", "Cl. picc."],
            TREBLE,
            IN_E_FLAT_ABOVE,
            Some(71),
            comfortable("G3", "Eb6"),
            Some("wind.reed.clarinet.eflat"),
        ),
        row(
            ClarinetBFlat,
            Woodwinds,
            ["Clarinet in B♭", "B♭クラリネット", "Clarinetto in Si♭"],
            ["Cl.", "Cl."],
            TREBLE,
            IN_B_FLAT,
            Some(71),
            comfortable("D3", "Bb5"),
            Some("wind.reed.clarinet.bflat"),
        ),
        row(
            ClarinetA,
            Woodwinds,
            ["Clarinet in A", "Aクラリネット", "Clarinetto in La"],
            ["Cl.", "Cl."],
            TREBLE,
            IN_A,
            Some(71),
            comfortable("C#3", "A5"),
            Some("wind.reed.clarinet.a"),
        ),
        row(
            BassClarinet,
            Woodwinds,
            ["Bass Clarinet", "バスクラリネット", "Clarinetto basso"],
            ["B. Cl.", "Cl. b."],
            TREBLE,
            NINTH_DOWN,
            Some(71),
            comfortable("D2", "Bb4"),
            Some("wind.reed.clarinet.bass"),
        ),
        row(
            Bassoon,
            Woodwinds,
            ["Bassoon", "ファゴット", "Fagotto"],
            ["Bsn.", "Fg."],
            BASS,
            None,
            Some(70),
            comfortable("Bb1", "G4"),
            Some("wind.reed.bassoon"),
        ),
        row(
            Contrabassoon,
            Woodwinds,
            ["Contrabassoon", "コントラファゴット", "Controfagotto"],
            ["Cbsn.", "Cfg."],
            BASS,
            OCTAVE_DOWN,
            Some(70),
            comfortable("Bb0", "G3"),
            Some("wind.reed.contrabassoon"),
        ),
        row(
            SopranoSax,
            Saxophones,
            ["Soprano Saxophone", "ソプラノサックス", "Sassofono soprano"],
            ["S. Sax.", "Sax sopr."],
            TREBLE,
            IN_B_FLAT,
            Some(64),
            comfortable("Ab3", "Eb6"),
            Some("wind.reed.saxophone.soprano"),
        ),
        row(
            AltoSax,
            Saxophones,
            ["Alto Saxophone", "アルトサックス", "Sassofono contralto"],
            ["A. Sax.", "Sax contr."],
            TREBLE,
            SIXTH_DOWN,
            Some(65),
            comfortable("Db3", "Ab5"),
            Some("wind.reed.saxophone.alto"),
        ),
        row(
            TenorSax,
            Saxophones,
            ["Tenor Saxophone", "テナーサックス", "Sassofono tenore"],
            ["T. Sax.", "Sax ten."],
            TREBLE,
            NINTH_DOWN,
            Some(66),
            comfortable("Ab2", "Eb5"),
            Some("wind.reed.saxophone.tenor"),
        ),
        row(
            BaritoneSax,
            Saxophones,
            [
                "Baritone Saxophone",
                "バリトンサックス",
                "Sassofono baritono",
            ],
            ["B. Sax.", "Sax bar."],
            TREBLE,
            THIRTEENTH_DOWN,
            Some(67),
            comfortable("Db2", "Ab4"),
            Some("wind.reed.saxophone.baritone"),
        ),
        row(
            Horn,
            Brass,
            ["Horn in F", "ホルン", "Corno in Fa"],
            ["Hn.", "Cor."],
            TREBLE,
            FIFTH_DOWN,
            Some(60),
            comfortable("Bb2", "F5"),
            Some("brass.french-horn"),
        ),
        row(
            TrumpetBFlat,
            Brass,
            ["Trumpet in B♭", "B♭トランペット", "Tromba in Si♭"],
            ["Tpt.", "Tr."],
            TREBLE,
            IN_B_FLAT,
            Some(56),
            comfortable("E3", "Bb5"),
            Some("brass.trumpet.bflat"),
        ),
        row(
            TrumpetC,
            Brass,
            ["Trumpet in C", "Cトランペット", "Tromba in Do"],
            ["Tpt.", "Tr."],
            TREBLE,
            None,
            Some(56),
            comfortable("F#3", "C6"),
            Some("brass.trumpet.c"),
        ),
        // General MIDI has no cornet, flugelhorn or euphonium: the nearest
        // brass stands in.
        row(
            Cornet,
            Brass,
            ["Cornet", "コルネット", "Cornetta"],
            ["Cnt.", "C.tta"],
            TREBLE,
            IN_B_FLAT,
            Some(56),
            comfortable("E3", "Bb5"),
            Some("brass.cornet"),
        ),
        row(
            Flugelhorn,
            Brass,
            ["Flugelhorn", "フリューゲルホルン", "Flicorno soprano"],
            ["Flug.", "Flic. s."],
            TREBLE,
            IN_B_FLAT,
            Some(56),
            comfortable("E3", "G5"),
            Some("brass.flugelhorn"),
        ),
        row(
            Trombone,
            Brass,
            ["Trombone", "トロンボーン", "Trombone"],
            ["Tbn.", "Trb."],
            BASS,
            None,
            Some(57),
            comfortable("E2", "Bb4"),
            Some("brass.trombone"),
        ),
        row(
            BassTrombone,
            Brass,
            ["Bass Trombone", "バストロンボーン", "Trombone basso"],
            ["B. Tbn.", "Trb. b."],
            BASS,
            None,
            Some(57),
            comfortable("Bb1", "G4"),
            Some("brass.trombone.bass"),
        ),
        row(
            Euphonium,
            Brass,
            ["Euphonium", "ユーフォニアム", "Eufonio"],
            ["Euph.", "Euf."],
            BASS,
            None,
            Some(58),
            comfortable("E2", "Bb4"),
            Some("brass.euphonium"),
        ),
        row(
            Tuba,
            Brass,
            ["Tuba", "チューバ", "Tuba"],
            ["Tba.", "Tb."],
            BASS,
            None,
            Some(58),
            comfortable("F1", "F4"),
            Some("brass.tuba"),
        ),
        row(
            Timpani,
            Struck,
            ["Timpani", "ティンパニ", "Timpani"],
            ["Timp.", "Timp."],
            BASS,
            None,
            Some(47),
            comfortable("D2", "A3"),
            Some("drum.timpani"),
        ),
        row(
            Glockenspiel,
            Struck,
            ["Glockenspiel", "グロッケンシュピール", "Campanelli"],
            ["Glock.", "Camp.lli"],
            TREBLE,
            TWO_OCTAVES_UP,
            Some(9),
            comfortable("G5", "C8"),
            Some("pitched-percussion.glockenspiel"),
        ),
        row(
            Xylophone,
            Struck,
            ["Xylophone", "シロフォン", "Xilofono"],
            ["Xyl.", "Xil."],
            TREBLE,
            OCTAVE_UP,
            Some(13),
            comfortable("F4", "C8"),
            Some("pitched-percussion.xylophone"),
        ),
        row(
            Vibraphone,
            Struck,
            ["Vibraphone", "ヴィブラフォン", "Vibrafono"],
            ["Vib.", "Vibr."],
            TREBLE,
            None,
            Some(11),
            comfortable("F3", "F6"),
            Some("pitched-percussion.vibraphone"),
        ),
        row(
            Marimba,
            Struck,
            ["Marimba", "マリンバ", "Marimba"],
            ["Mar.", "Mar."],
            GRAND,
            None,
            Some(12),
            comfortable("A2", "C7"),
            Some("pitched-percussion.marimba"),
        ),
        row(
            TubularBells,
            Struck,
            ["Tubular Bells", "チューブラーベル", "Campane tubolari"],
            ["T. B.", "Camp."],
            TREBLE,
            None,
            Some(14),
            comfortable("C4", "F5"),
            Some("pitched-percussion.tubular-bells"),
        ),
        row(
            Instrument::Percussion,
            Struck,
            ["Percussion", "打楽器", "Percussioni"],
            ["Perc.", "Perc."],
            DRUMS,
            None,
            None,
            None,
            None,
        ),
        row(
            DrumSet,
            Struck,
            ["Drum Set", "ドラムセット", "Batteria"],
            ["Dr.", "Batt."],
            DRUMS,
            None,
            None,
            None,
            Some("drum.group.set"),
        ),
        row(
            Harp,
            Keyboards,
            ["Harp", "ハープ", "Arpa"],
            ["Hp.", "Arp."],
            GRAND,
            None,
            Some(46),
            comfortable("C1", "G7"),
            Some("pluck.harp"),
        ),
        row(
            Piano,
            Keyboards,
            ["Piano", "ピアノ", "Pianoforte"],
            ["Pno.", "Pf."],
            GRAND,
            None,
            Some(0),
            comfortable("A0", "C8"),
            Some("keyboard.piano"),
        ),
        row(
            Celesta,
            Keyboards,
            ["Celesta", "チェレスタ", "Celesta"],
            ["Cel.", "Cel."],
            GRAND,
            OCTAVE_UP,
            Some(8),
            comfortable("C4", "C8"),
            Some("keyboard.celesta"),
        ),
        row(
            Harpsichord,
            Keyboards,
            ["Harpsichord", "チェンバロ", "Clavicembalo"],
            ["Hpsd.", "Cemb."],
            GRAND,
            None,
            Some(6),
            comfortable("F1", "F6"),
            Some("keyboard.harpsichord"),
        ),
        row(
            Organ,
            Keyboards,
            ["Organ", "オルガン", "Organo"],
            ["Org.", "Org."],
            ORGAN,
            None,
            Some(19),
            comfortable("C2", "C7"),
            Some("keyboard.organ"),
        ),
        row(
            ElectricPiano,
            Keyboards,
            [
                "Electric Piano",
                "エレクトリックピアノ",
                "Pianoforte elettrico",
            ],
            ["E. Pno.", "Pf. el."],
            GRAND,
            None,
            Some(4),
            comfortable("E1", "E7"),
            Some("keyboard.piano.electric"),
        ),
        row(
            Synthesizer,
            Keyboards,
            ["Synthesizer", "シンセサイザー", "Sintetizzatore"],
            ["Synth.", "Sint."],
            GRAND,
            None,
            Some(81),
            None,
            None,
        ),
        row(
            Guitar,
            Plucked,
            ["Guitar", "ギター", "Chitarra"],
            ["Gtr.", "Chit."],
            TREBLE,
            OCTAVE_DOWN,
            Some(24),
            comfortable("E2", "E5"),
            Some("pluck.guitar"),
        ),
        row(
            ElectricGuitar,
            Plucked,
            ["Electric Guitar", "エレキギター", "Chitarra elettrica"],
            ["E. Gtr.", "Chit. el."],
            TREBLE,
            OCTAVE_DOWN,
            Some(27),
            comfortable("E2", "C6"),
            Some("pluck.guitar.electric"),
        ),
        row(
            ElectricBass,
            Plucked,
            ["Electric Bass", "エレキベース", "Basso elettrico"],
            ["E. B.", "B. el."],
            BASS,
            OCTAVE_DOWN,
            Some(33),
            comfortable("E1", "G3"),
            Some("pluck.bass.electric"),
        ),
        row(
            Ukulele,
            Plucked,
            ["Ukulele", "ウクレレ", "Ukulele"],
            ["Uke.", "Uke."],
            TREBLE,
            None,
            Some(24),
            comfortable("C4", "A5"),
            Some("pluck.ukulele"),
        ),
        row(
            Mandolin,
            Plucked,
            ["Mandolin", "マンドリン", "Mandolino"],
            ["Mdn.", "Mand."],
            TREBLE,
            None,
            Some(24),
            comfortable("G3", "D6"),
            Some("pluck.mandolin"),
        ),
        row(
            Voice,
            Voices,
            ["Voice", "歌", "Voce"],
            ["Vo.", "V."],
            TREBLE,
            None,
            Some(52),
            comfortable("A3", "F5"),
            Some("voice.vocals"),
        ),
        row(
            Soprano,
            Voices,
            ["Soprano", "ソプラノ", "Soprano"],
            ["S.", "S."],
            TREBLE,
            None,
            Some(52),
            comfortable("C4", "A5"),
            Some("voice.soprano"),
        ),
        row(
            MezzoSoprano,
            Voices,
            ["Mezzo-Soprano", "メゾソプラノ", "Mezzosoprano"],
            ["M.", "Ms."],
            TREBLE,
            None,
            Some(52),
            comfortable("A3", "F5"),
            Some("voice.mezzo-soprano"),
        ),
        row(
            Alto,
            Voices,
            ["Alto", "アルト", "Contralto"],
            ["A.", "C."],
            TREBLE,
            None,
            Some(52),
            comfortable("G3", "D5"),
            Some("voice.alto"),
        ),
        row(
            Tenor,
            Voices,
            ["Tenor", "テノール", "Tenore"],
            ["T.", "T."],
            TREBLE_8VB,
            None,
            Some(52),
            comfortable("C3", "A4"),
            Some("voice.tenor"),
        ),
        row(
            Baritone,
            Voices,
            ["Baritone", "バリトン", "Baritono"],
            ["Bar.", "Bar."],
            BASS,
            None,
            Some(52),
            comfortable("A2", "F4"),
            Some("voice.baritone"),
        ),
        row(
            Bass,
            Voices,
            ["Bass", "バス", "Basso"],
            ["B.", "B."],
            BASS,
            None,
            Some(52),
            comfortable("E2", "E4"),
            Some("voice.bass"),
        ),
        row(
            Violin,
            Strings,
            ["Violin", "ヴァイオリン", "Violino"],
            ["Vln.", "Vl."],
            TREBLE,
            None,
            Some(40),
            comfortable("G3", "B6"),
            Some("strings.violin"),
        ),
        row(
            Viola,
            Strings,
            ["Viola", "ヴィオラ", "Viola"],
            ["Vla.", "Vla."],
            ALTO,
            None,
            Some(41),
            comfortable("C3", "A5"),
            Some("strings.viola"),
        ),
        row(
            Cello,
            Strings,
            ["Cello", "チェロ", "Violoncello"],
            ["Vc.", "Vc."],
            BASS,
            None,
            Some(42),
            comfortable("C2", "D5"),
            Some("strings.cello"),
        ),
        row(
            DoubleBass,
            Strings,
            ["Double Bass", "コントラバス", "Contrabbasso"],
            ["D.B.", "Cb."],
            BASS,
            OCTAVE_DOWN,
            Some(43),
            comfortable("E1", "G3"),
            Some("strings.contrabass"),
        ),
        row(
            TrebleStaff,
            Staves,
            ["Treble staff", "ト音譜表", "Rigo in chiave di violino"],
            ["", ""],
            TREBLE,
            None,
            None,
            None,
            None,
        ),
        row(
            BassStaff,
            Staves,
            ["Bass staff", "ヘ音譜表", "Rigo in chiave di basso"],
            ["", ""],
            BASS,
            None,
            None,
            None,
            None,
        ),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Part, Score, Staff};

    /// The rows that are instruments, not plain staves.
    fn instruments() -> impl Iterator<Item = &'static Row> {
        Instrument::all()
            .iter()
            .filter(|row| row.family != Family::Staves)
    }

    fn read(name: &str) -> Option<Instrument> {
        Instrument::from_name(name, None)
    }

    #[test]
    fn instrument_rows_are_in_order_and_named_in_each_language() {
        for (index, row) in Instrument::all().iter().enumerate() {
            assert_eq!(row.instrument as usize, index);
            for language in NameLanguage::ALL {
                let name = row.name(language);
                assert!(!name.is_empty(), "{:?} {language:?}", row.instrument);
                assert_eq!(
                    row.short_name(language).is_empty(),
                    row.family == Family::Staves,
                    "{:?} {language:?}",
                    row.instrument
                );
                let same = Instrument::all()
                    .iter()
                    .filter(|other| other.name(language) == name)
                    .count();
                assert_eq!(same, 1, "{name} in {language:?}");
            }
        }
        assert_eq!(instruments().count(), 57);
    }

    #[test]
    fn instrument_names_read_as_themselves() {
        for row in instruments() {
            for name in row.names {
                for transpose in [None, row.transpose] {
                    assert_eq!(
                        Instrument::from_name(name, transpose),
                        Some(row.instrument),
                        "{name} with {transpose:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn instrument_key_in_a_name_decides() {
        use Instrument::*;
        for (name, expected) in [
            ("Clarinet in A", ClarinetA),
            ("Clarinet (in A)", ClarinetA),
            ("E♭ Clarinet", ClarinetEFlat),
            ("Eb Clarinet", ClarinetEFlat),
            ("Clarinetto in La", ClarinetA),
            ("Trumpet in C", TrumpetC),
            ("B♭ Trumpet", TrumpetBFlat),
            ("Saxophone in B♭", TenorSax),
            ("Horn in F", Horn),
            // A key no row has leaves the instrument the word says.
            ("Horn in D", Horn),
        ] {
            assert_eq!(read(name), Some(expected), "{name}");
        }
        // The stated key goes before the transposition.
        let in_a = ClarinetA.row().transpose;
        assert_eq!(
            Instrument::from_name("Clarinet in B♭", in_a),
            Some(ClarinetBFlat)
        );
        let in_b_flat = SopranoSax.row().transpose;
        assert_eq!(
            Instrument::from_name("Sax in B♭", in_b_flat),
            Some(SopranoSax)
        );
    }

    #[test]
    fn instrument_transposition_decides_without_a_key() {
        use Instrument::*;
        for (name, of, expected) in [
            ("Clarinet", ClarinetA, ClarinetA),
            ("Clarinet", ClarinetEFlat, ClarinetEFlat),
            ("Trumpet", TrumpetBFlat, TrumpetBFlat),
            ("Alto", AltoSax, AltoSax),
            ("Tenor", TenorSax, TenorSax),
            ("Soprano", SopranoSax, SopranoSax),
            ("Bass", DoubleBass, DoubleBass),
            ("Baritone", BaritoneSax, BaritoneSax),
            ("Sax", BaritoneSax, BaritoneSax),
        ] {
            let transpose = of.row().transpose;
            assert_eq!(
                Instrument::from_name(name, transpose),
                Some(expected),
                "{name} with {transpose:?}"
            );
        }
        // Without one a word means the first it may.
        assert_eq!(read("Clarinet"), Some(ClarinetBFlat));
        // Concert pitch is a transposition too, the C trumpet's.
        assert_eq!(read("Trumpet"), Some(TrumpetC));
        assert_eq!(read("Alto"), Some(Alto));
        assert_eq!(read("Bass"), Some(Bass));
        assert_eq!(read("Sax"), Some(AltoSax));
    }

    #[test]
    fn instrument_numbers_and_plurals_are_read() {
        use Instrument::*;
        for (name, expected) in [
            ("Violin I", Violin),
            ("Violin II", Violin),
            ("Violins", Violin),
            ("Flute 1", Flute),
            ("Flutes 1.2", Flute),
            ("フルート1", Flute),
            ("Aクラリネット 2", ClarinetA),
            ("Ｃトランペット", TrumpetC),
            ("Campanelli II", Glockenspiel),
            ("Horns in F", Horn),
            ("Baritone BC", Euphonium),
            ("Baritone T.C.", Euphonium),
            ("Vocals", Voice),
            ("Drums", DrumSet),
            ("Flute / Flauto", Flute),
        ] {
            assert_eq!(read(name), Some(expected), "{name}");
        }
        for name in [
            "Soprano / Alto",
            "Flute, Oboe",
            "Alto Clarinet",
            "Bass Flute",
            "Melody",
            "Treble staff",
            "1 2",
            "",
        ] {
            assert_eq!(read(name), None, "{name}");
        }
    }

    #[test]
    fn instrument_search_finds_every_language() {
        use Instrument::*;
        for row in Instrument::all() {
            for text in row.names {
                assert!(Instrument::search(text).contains(&row.instrument), "{text}");
            }
        }
        for (text, expected) in [
            ("cel", vec![Celesta, Cello]),
            ("チェロ", vec![Cello]),
            ("violoncello", vec![Cello]),
            ("vc", vec![Cello]),
            ("bass cl", vec![BassClarinet]),
            // "B" is also how German writes B flat.
            ("b. cl", vec![ClarinetBFlat, BassClarinet]),
            ("corno", vec![EnglishHorn, Horn]),
            ("sax", vec![SopranoSax, AltoSax, TenorSax, BaritoneSax]),
            // A word the reader knows and no name has.
            ("バイオリン", vec![Violin]),
            ("ホルン", vec![EnglishHorn, Horn, Flugelhorn]),
        ] {
            assert_eq!(Instrument::search(text), expected, "{text}");
        }
        // Latin text is found at the start of a word only.
        assert!(!Instrument::search("horn").contains(&Flugelhorn));
        assert!(Instrument::search("xyz").is_empty());
        assert_eq!(Instrument::search(" ").len(), Instrument::all().len());
    }

    #[test]
    fn instrument_search_folds_width_and_hiragana() {
        use Instrument::*;
        assert_eq!(Instrument::search("ＣＥＬＬＯ"), [Cello]);
        assert_eq!(Instrument::search("ちぇろ"), [Cello]);
        assert_eq!(Instrument::search("ふるーと"), [Flute, AltoFlute]);
        // A flat sign is found as the letter that is typed for it.
        assert_eq!(Instrument::search("clarinet in bb"), [ClarinetBFlat]);
        assert_eq!(Instrument::search("Clarinet in B♭"), [ClarinetBFlat]);
    }

    #[test]
    fn instrument_search_preselects_the_likeliest() {
        use Instrument::*;
        use NameLanguage::{English, Italian, Japanese};
        // The same with the interface in English and in Japanese.
        for (text, expected) in [
            // Not the harpsichord, which Italian calls Clavicembalo.
            ("cl", Some(ClarinetBFlat)),
            ("clarinet", Some(ClarinetBFlat)),
            ("trumpet", Some(TrumpetBFlat)),
            ("clarinet in a", Some(ClarinetA)),
            ("clarinet in", Some(ClarinetBFlat)),
            ("Trumpet in C", Some(TrumpetC)),
            ("くら", Some(ClarinetBFlat)),
            ("クラリネット", Some(ClarinetBFlat)),
            ("トラ", Some(TrumpetBFlat)),
            ("ヴァ", Some(Violin)),
            ("バイ", Some(Violin)),
            ("チェ", Some(Cello)),
            ("ちぇろ", Some(Cello)),
            ("bass", Some(Bass)),
            ("sax", Some(AltoSax)),
            ("horn", Some(Horn)),
            ("cel", Some(Cello)),
            ("FL", Some(Flute)),
            ("vc", Some(Cello)),
            ("xyz", None),
            (" ", None),
        ] {
            for language in [English, Japanese] {
                assert_eq!(
                    Instrument::best_match(text, language),
                    expected,
                    "{text} {language:?}"
                );
            }
        }
        // A name in the language of the interface goes first.
        assert_eq!(Instrument::best_match("cor", English), Some(Cornet));
        assert_eq!(Instrument::best_match("cor", Italian), Some(Horn));
    }

    #[test]
    fn instrument_ranges_lie_within_the_widest() {
        for row in instruments() {
            let Some((low, high)) = row.range else {
                continue;
            };
            assert!(low < high, "{:?}", row.instrument);
            let ranged = names::terms()
                .iter()
                .filter(|terms| terms.range.is_some() && terms.means.contains(&row.instrument));
            // Words of its own say more than words it shares with others.
            let own: Vec<_> = ranged
                .clone()
                .filter(|terms| terms.means.len() == 1)
                .collect();
            let held = if own.is_empty() {
                ranged.collect()
            } else {
                own
            };
            for terms in held {
                let (widest_low, widest_high) = terms.range.expect("filtered above");
                assert!(
                    i32::from(low) >= note_number(widest_low)
                        && widest_high.is_none_or(|top| i32::from(high) <= note_number(top)),
                    "{:?} leaves {:?}",
                    row.instrument,
                    terms.words
                );
            }
        }
    }

    #[test]
    fn instrument_notes_count_as_pitches_do() {
        use crate::{Pitch, Step};
        assert_eq!(note_number("C4"), Pitch::new(Step::C, 0, 4).midi_number());
        assert_eq!(note_number("Bb3"), Pitch::new(Step::B, -1, 3).midi_number());
        for terms in names::terms() {
            if let Some((low, Some(high))) = terms.range {
                assert!(note_number(low) < note_number(high), "{:?}", terms.words);
            }
        }
    }

    #[test]
    fn instrument_of_a_nameless_grand_staff_is_a_piano() {
        let part = |name: Option<&str>, staves: usize| Part {
            name: name.map(str::to_owned),
            staves: (0..staves).map(|_| Staff::new(Vec::new())).collect(),
            ..Part::default()
        };
        let score = Score {
            parts: vec![
                part(None, 2),
                part(None, 1),
                part(Some("Melody"), 2),
                part(Some("Cello"), 1),
            ],
            ..Score::default()
        };
        let found: Vec<_> = (0..5).map(|part| score.instrument_of(part)).collect();
        assert_eq!(
            found,
            [
                Some(Instrument::Piano),
                None,
                None,
                Some(Instrument::Cello),
                None
            ]
        );
    }

    #[test]
    fn instrument_of_a_part_that_states_one() {
        let part = Part {
            name: Some("Flute".to_owned()),
            instrument: Some(Instrument::Tuba),
            ..Part::default()
        };
        let score = Score {
            parts: vec![part.clone()],
            ..Score::default()
        };
        assert_eq!(score.instrument_of(0), Some(Instrument::Tuba));
        let unsaid = Part {
            instrument: None,
            ..part.clone()
        };
        assert_ne!(part, unsaid);
    }
}
