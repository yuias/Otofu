use otofu_model::{
    Chord, Duration, Event, Instrument, Lyric, Measure, NoteValue, NoteheadShape, Part, PartGroup,
    Pitch, Score, Staff, Step, Syllabic, Voice,
};
use otofu_playback::{drum_key, part_sound};

fn named(name: &str) -> Part {
    Part {
        name: Some(name.into()),
        ..Part::default()
    }
}

/// A part with one sung note.
fn sung(name: &str) -> Part {
    let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
    chord.lyrics.push(Lyric {
        number: 1,
        text: "la".into(),
        syllabic: Syllabic::Single,
        extend: false,
        align: Default::default(),
    });
    let mut voice = Voice::new(1);
    voice.events.push(Event::Chord(chord));
    let mut measure = Measure::default();
    measure.voices.push(voice);
    Part {
        staves: vec![Staff::new(vec![measure])],
        ..named(name)
    }
}

fn score_of(parts: Vec<Part>) -> Score {
    Score {
        parts,
        ..Score::default()
    }
}

fn program(name: &str) -> u8 {
    part_sound(&score_of(vec![named(name)]), 0).program
}

fn program_sung(name: &str) -> u8 {
    part_sound(&score_of(vec![sung(name)]), 0).program
}

#[test]
fn one_name_per_family_in_each_language() {
    let names: &[(&str, u8)] = &[
        ("Piccolo", 72),
        ("Ottavino", 72),
        ("ピッコロ", 72),
        ("Flute", 73),
        ("Flauto", 73),
        ("Flöte", 73),
        ("フルート", 73),
        ("Oboe", 68),
        ("オーボエ", 68),
        ("English Horn", 69),
        ("Corno inglese", 69),
        ("Englischhorn", 69),
        ("イングリッシュホルン", 69),
        ("Clarinet", 71),
        ("Clarinetto", 71),
        ("Klarinette", 71),
        ("クラリネット", 71),
        ("Bassoon", 70),
        ("Fagotto", 70),
        ("Fagott", 70),
        ("ファゴット", 70),
        ("Soprano Sax", 64),
        ("Alto Saxophone", 65),
        ("Tenor Sax", 66),
        ("Baritone Saxophone", 67),
        ("Altsaxophon", 65),
        ("Sassofono tenore", 66),
        ("アルトサックス", 65),
        ("テナーサックス", 66),
        ("テナー・サックス", 66),
        ("テナー サックス", 66),
        ("Horn in F", 60),
        ("Corno", 60),
        ("ホルン", 60),
        ("Trumpet", 56),
        ("Tromba", 56),
        ("Trompete", 56),
        ("トランペット", 56),
        ("Trombone", 57),
        ("Posaune", 57),
        ("トロンボーン", 57),
        ("Tuba", 58),
        ("チューバ", 58),
        ("Cornet in B♭", 56),
        ("Flugelhorn", 56),
        ("フリューゲルホルン", 56),
        ("Euphonium", 58),
        ("ユーフォニアム", 58),
        ("Recorder", 74),
        ("Blockflöte", 74),
        ("Flauto dolce", 74),
        ("リコーダー", 74),
        ("Accordion", 21),
        ("Ukulele", 24),
        ("Timpani", 47),
        ("Pauken", 47),
        ("ティンパニ", 47),
        ("Glockenspiel", 9),
        ("グロッケン", 9),
        ("Celesta", 8),
        ("チェレスタ", 8),
        ("Vibraphone", 11),
        ("Vibrafono", 11),
        ("ビブラフォン", 11),
        ("Marimba", 12),
        ("マリンバ", 12),
        ("Xylophone", 13),
        ("Xilofono", 13),
        ("シロフォン", 13),
        ("木琴", 13),
        ("Tubular Bells", 14),
        ("Röhrenglocken", 14),
        ("チューブラーベル", 14),
        ("Harp", 46),
        ("Arpa", 46),
        ("Harfe", 46),
        ("ハープ", 46),
        ("Organ", 19),
        ("Organo", 19),
        ("Orgel", 19),
        ("オルガン", 19),
        ("Harpsichord", 6),
        ("ハープシコード", 6),
        ("Cembalo", 6),
        ("チェンバロ", 6),
        ("Guitar", 24),
        ("Gitarre", 24),
        ("Chitarra", 24),
        ("ギター", 24),
        ("Electric Guitar", 27),
        ("エレキギター", 27),
        ("クリーンエレキギター", 27),
        ("Electric Bass", 33),
        ("エレキベース", 33),
        ("Violin", 40),
        ("Violino I", 40),
        ("Geige", 40),
        ("ヴァイオリン", 40),
        ("Viola", 41),
        ("Bratsche", 41),
        ("ビオラ", 41),
        ("Cello", 42),
        ("Violoncello", 42),
        ("チェロ", 42),
        ("Double Bass", 43),
        ("Contrabbasso", 43),
        ("Kontrabass", 43),
        ("コントラバス", 43),
        ("Strings", 48),
        ("Archi", 48),
        ("Streicher", 48),
        ("ストリングス", 48),
        ("Choir", 52),
        ("Voice", 52),
        ("Coro", 52),
        ("Chor", 52),
        ("ボーカル", 52),
        ("合唱", 52),
    ];
    for &(name, expected) in names {
        assert_eq!(program(name), expected, "{name}");
    }
}

#[test]
fn a_short_word_does_not_match_inside_another() {
    // "horn", "bass", "viola", "alto" and "cor" sit inside longer names.
    let names: &[(&str, u8)] = &[
        ("English Horn", 69),
        ("Cor anglais", 69),
        ("Cor", 60),
        ("Corno inglese", 69),
        ("Bass Clarinet in B♭", 71),
        ("Bassoon", 70),
        ("Bassoons", 70),
        ("Contrabassoon", 70),
        ("Contrabass", 43),
        ("Double Bass", 43),
        ("Bass Guitar", 33),
        ("Bass Trombone", 57),
        ("Violas", 41),
        ("Violoncelli", 42),
        ("Alto Sax", 65),
        ("E♭ Baritone Saxophone", 67),
        ("Alto Flute", 73),
        // A German compound ends in its instrument.
        ("Bassklarinette", 71),
        ("Altflöte", 73),
        ("Piccoloflöte", 72),
        ("Bassposaune", 57),
        ("Tenorsax", 66),
        ("Bassgitarre", 33),
        ("Kontrabassposaune", 57),
        ("Horns", 60),
        ("Flutes 1 2", 73),
        // Nothing here names an instrument, whatever it contains.
        ("Corner", 0),
        ("Hornet", 0),
        ("Basset", 0),
        ("Violating", 0),
        ("Alton", 0),
        ("Chords", 0),
        ("Sixty", 0),
    ];
    for &(name, expected) in names {
        assert_eq!(program(name), expected, "{name}");
    }
}

#[test]
fn names_as_imports_write_them() {
    let names: &[(&str, u8)] = &[
        ("Clarinet in B♭", 71),
        ("Clarinets in Bb", 71),
        ("B♭ Bass Clarinet", 71),
        ("1st B♭ Trumpet", 56),
        ("E♭ Alto Saxophone", 65),
        ("Part 3\nC / B♭ / E♭ / F", 0),
        ("English\nHorn", 69),
        ("Violin\nI", 40),
        ("Classical Guitar", 24),
        // Full-width letters and spaces, and the numbers beside them.
        ("ホルン　１　２", 60),
        ("Ｈｏｒｎ　ｉｎ　Ｆ", 60),
        ("フルート ２", 73),
        ("Percussion", 0),
    ];
    for &(name, expected) in names {
        assert_eq!(program(name), expected, "{name:?}");
    }
}

#[test]
fn players_numbers_take_their_groups_name() {
    let score = Score {
        parts: vec![
            named("Flute"),
            named("1 2"),
            named("3 4"),
            named("3"),
            named("1"),
        ],
        groups: vec![
            PartGroup {
                first: 1,
                end: 3,
                name: Some("Horns\nin F".into()),
                ..PartGroup::default()
            },
            PartGroup {
                first: 3,
                end: 5,
                name: Some("Trombones".into()),
                ..PartGroup::default()
            },
        ],
        ..Score::default()
    };
    let programs: Vec<u8> = (0..5)
        .map(|part| part_sound(&score, part).program)
        .collect();
    assert_eq!(programs, [73, 60, 60, 57, 57]);

    // A part with no text at all is not given the group's name either.
    let mut unnamed = score.clone();
    unnamed.parts[1] = Part::default();
    assert_eq!(part_sound(&unnamed, 1).program, 0);

    // The group is only asked where the part's own text holds no letters.
    let mut score = score;
    score.parts[1] = named("Violin 1");
    assert_eq!(part_sound(&score, 1).program, 40);
}

#[test]
fn bass_is_a_voice_only_with_lyrics() {
    assert_eq!(program("Bass"), 32);
    assert_eq!(program_sung("Bass"), 52);
    assert_eq!(program("Acoustic Bass"), 32);
    assert_eq!(program("Basses"), 32);
    // The other voices need lyrics to count, and "bass" is the only one that
    // plays on without them.
    for name in ["Soprano", "Alto", "Tenor", "Baritone", "Tenor\nBass"] {
        assert_eq!(program_sung(name), 52, "{name:?} sung");
    }
    for name in ["Soprano", "Alto", "Tenor", "Baritone"] {
        assert_eq!(program(name), 0, "{name:?} unsung");
    }
    // An instrument's own name wins over a voice word, with or without lyrics.
    assert_eq!(program_sung("Alto Sax"), 65);
    assert_eq!(program_sung("Double Bass"), 43);
    assert_eq!(program_sung("Piano"), 0);
}

#[test]
fn a_part_without_a_name_or_a_match_is_a_piano() {
    assert_eq!(part_sound(&score_of(vec![Part::default()]), 0).program, 0);
    assert_eq!(program("Piano"), 0);
    assert_eq!(program("アコースティックピアノ"), 0);
    assert_eq!(program("MusicXML Part"), 0);
    assert_eq!(program(""), 0);
    assert_eq!(part_sound(&score_of(vec![named("Flute")]), 7).program, 0);
}

#[test]
fn the_instrument_goes_before_the_name() {
    let sound = |name: &str, instrument| {
        let part = Part {
            instrument: Some(instrument),
            ..named(name)
        };
        part_sound(&score_of(vec![part]), 0).program
    };
    assert_eq!(sound("Melody", Instrument::Flute), 73);
    assert_eq!(sound("Flute", Instrument::Tuba), 58);
    // A singer's bass is no string bass, with lyrics or without.
    assert_eq!(sound("Bass", Instrument::Bass), 52);
    assert_eq!(sound("Violin", Instrument::Piano), 0);
    // Drums have no program, so the name is all there is.
    assert_eq!(sound("Xylophone", Instrument::Percussion), 13);
}

#[test]
fn the_display_name_is_read_where_the_name_is_missing() {
    let part = Part {
        name_display: Some("Clarinet in B♭".into()),
        ..Part::default()
    };
    assert_eq!(part_sound(&score_of(vec![part]), 0).program, 71);
}

fn key(position: Option<(Step, i8)>, head: NoteheadShape) -> u8 {
    drum_key(&score_of(vec![Part::default()]), 0, position, head)
}

#[test]
fn every_drum_position_gives_its_key() {
    use NoteheadShape::{CircleX, Diamond, Normal, Triangle, X};
    use Step::{A, B, C, D, E, F, G};
    // Every head of a position that has no key of its own for it gives the
    // position's common key, as the head list shows.
    let heads = [Normal, X, CircleX, Diamond, Triangle];
    type Own = &'static [(NoteheadShape, u8)];
    let rows: &[(Step, i8, Own, u8)] = &[
        (F, 4, &[], 36),
        (D, 4, &[], 44),
        (G, 4, &[], 41),
        (A, 4, &[], 43),
        (B, 4, &[], 45),
        (C, 5, &[(X, 37)], 38),
        (D, 5, &[(X, 54)], 47),
        (E, 5, &[(Triangle, 56)], 48),
        (F, 5, &[(X, 51), (Diamond, 53)], 50),
        (G, 5, &[(CircleX, 46)], 42),
        (A, 5, &[], 49),
        (B, 5, &[], 57),
    ];
    for &(step, octave, own, common) in rows {
        for head in heads {
            let expected = own
                .iter()
                .find_map(|&(shape, key)| (shape == head).then_some(key))
                .unwrap_or(common);
            assert_eq!(
                key(Some((step, octave)), head),
                expected,
                "{step:?}{octave} {head:?}"
            );
        }
    }
}

/// The heads the MIDI crate draws a drum key with, copied from its table (a
/// private one): key, display step and octave, head.
const DRAWN: &[(u8, Step, i8, NoteheadShape)] = {
    use NoteheadShape::{CircleX, Diamond, Normal, Triangle, X};
    use Step::{A, B, C, D, E, F, G};
    &[
        (35, F, 4, Normal),
        (36, F, 4, Normal),
        (37, C, 5, X),
        (38, C, 5, Normal),
        (39, C, 5, X),
        (40, C, 5, Normal),
        (41, G, 4, Normal),
        (42, G, 5, X),
        (43, A, 4, Normal),
        (44, D, 4, X),
        (45, B, 4, Normal),
        (46, G, 5, CircleX),
        (47, D, 5, Normal),
        (48, E, 5, Normal),
        (49, A, 5, X),
        (50, F, 5, Normal),
        (51, F, 5, X),
        (52, B, 5, X),
        (53, F, 5, Diamond),
        (54, D, 5, X),
        (55, B, 5, X),
        (56, E, 5, Triangle),
        (57, B, 5, X),
        (59, D, 5, X),
    ]
};

#[test]
fn the_table_inverts_the_one_that_draws_keys() {
    // Keys that share a place and head with a commoner one come back as it:
    // 35 as 36, 40 as 38, 39 as 37, 59 as 54, and 52 and 55 as 57.
    let collapsed = [(35, 36), (40, 38), (39, 37), (59, 54), (52, 57), (55, 57)];
    for &(drawn, step, octave, head) in DRAWN {
        let expected = collapsed
            .iter()
            .find_map(|&(from, to)| (from == drawn).then_some(to))
            .unwrap_or(drawn);
        assert_eq!(key(Some((step, octave)), head), expected, "key {drawn}");
    }
}

#[test]
fn elsewhere_the_name_decides_then_a_snare() {
    let at = |name: &str, position: Option<(Step, i8)>| {
        drum_key(
            &score_of(vec![named(name)]),
            0,
            position,
            NoteheadShape::Normal,
        )
    };
    let nowhere = Some((Step::C, 4));
    for (name, expected) in [
        ("Bass Drum", 36),
        ("Cymbals", 49),
        ("Triangle", 81),
        ("Tambourine", 54),
        ("Wood Block", 76),
        ("Woodblocks", 76),
        ("Percussion 1:\nSnare Drum, Bass Drum", 36),
        ("Drum Set", 38),
        ("", 38),
    ] {
        assert_eq!(at(name, nowhere), expected, "{name:?} off the table");
        assert_eq!(at(name, None), expected, "{name:?} without a position");
    }
    // A place in the table is not for the name to change.
    assert_eq!(at("Triangle", Some((Step::F, 4))), 36);
    // A triangle head on a triangle part is the cowbell place's own key.
    assert_eq!(
        drum_key(
            &score_of(vec![named("Triangle")]),
            0,
            Some((Step::E, 5)),
            NoteheadShape::Triangle
        ),
        56
    );
}

#[test]
fn a_part_the_score_lacks_is_a_snare() {
    let score = score_of(vec![named("Triangle")]);
    assert_eq!(drum_key(&score, 3, None, NoteheadShape::Normal), 38);
}
