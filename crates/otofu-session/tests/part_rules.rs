//! The order, brackets and numbers of the parts, followed through edits.

use std::collections::HashSet;

use otofu_model::{
    Blank, GroupSymbol, Id, Instrument, Key, NameLanguage, PartGroup, Score, TimeSignature,
};
use otofu_session::parts::{self, NewPart, rules};

use Instrument::*;
use NameLanguage::{English, Italian, Japanese};

fn new_part(instrument: Instrument, language: NameLanguage) -> NewPart {
    let row = instrument.row();
    NewPart {
        instrument: Some(instrument),
        source_id: String::new(),
        name: Some(row.name(language).to_owned()),
        short: Some(row.short_name(language).to_owned()),
        clefs: instrument.clefs(),
        transpose: row.transpose,
    }
}

/// A score of one part, as a new document has it.
fn one(instrument: Instrument, language: NameLanguage) -> Score {
    let row = instrument.row();
    let mut score = Score::blank(&Blank {
        clefs: instrument.clefs(),
        key: Key::default(),
        time: TimeSignature::new(4, 4),
        measures: 1,
    });
    let part = &mut score.parts[0];
    part.instrument = Some(instrument);
    part.name = Some(row.name(language).to_owned());
    part.abbreviation = Some(row.short_name(language).to_owned());
    part.transpose = row.transpose;
    score
}

/// Puts a part at the foot, as a file or a person leaves it: no rule runs.
fn append(score: &mut Score, part: NewPart) {
    parts::put_in(score, score.parts.len(), part, &HashSet::new());
}

/// Parts that state no instrument, each with a name and no short name, as a
/// file may have them.
fn written(names: &[(&str, Instrument)]) -> Score {
    let mut score = one(names[0].1, English);
    for &(_, instrument) in &names[1..] {
        append(&mut score, new_part(instrument, English));
    }
    for (part, &(name, _)) in score.parts.iter_mut().zip(names) {
        part.instrument = None;
        part.name = Some(name.to_owned());
        part.abbreviation = None;
    }
    score
}

/// The parts and groups, ids among them.
fn exact(score: &Score) -> String {
    format!("{:?}{:?}", score.parts, score.groups)
}

/// Makes an edit of the parts as the editors will: one command, which its
/// inverse takes back.
fn edit(score: &mut Score, change: impl FnOnce(&mut Score, NameLanguage)) {
    let followed = rules::follows(score);
    let language = rules::name_language(score, None, English);
    let mut after = score.clone();
    change(&mut after, language);
    rules::dressed(&mut after, &followed, language);

    let mut applied = score.clone();
    let inverse = applied
        .apply(parts::between(score, &after))
        .expect("the plan applies");
    assert_eq!(exact(&applied), exact(&after));
    let mut undone = applied.clone();
    undone.apply(inverse).expect("the inverse applies");
    assert_eq!(exact(&undone), exact(score));
    *score = applied;
}

fn add_below(score: &mut Score, instrument: Instrument, below: Option<Id>) {
    edit(score, |score, language| {
        let at = rules::placed_in(score, instrument, below);
        let part = new_part(instrument, language);
        parts::put_in(score, at, part, &HashSet::new());
    });
}

fn add(score: &mut Score, instrument: Instrument) {
    add_below(score, instrument, None);
}

fn remove(score: &mut Score, at: usize) {
    edit(score, |score, _| {
        parts::take_out(score, at).expect("another part stays");
    });
}

fn shift(score: &mut Score, from: usize, to: usize) {
    edit(score, |score, _| {
        parts::move_to(score, from, to);
    });
}

fn names(score: &Score) -> Vec<&str> {
    score
        .parts
        .iter()
        .map(|part| part.name.as_deref().unwrap_or("?"))
        .collect()
}

fn shorts(score: &Score) -> Vec<&str> {
    score
        .parts
        .iter()
        .map(|part| part.abbreviation.as_deref().unwrap_or("?"))
        .collect()
}

/// Each group as the parts it is over and whether bar lines run through it, the
/// outer before the inner. All are brackets without a name.
fn brackets(groups: &[PartGroup]) -> Vec<(usize, usize, bool)> {
    let mut spans: Vec<_> = groups
        .iter()
        .map(|group| {
            assert_eq!(group.symbol, GroupSymbol::Bracket);
            assert_eq!(group.name, None);
            (group.first, group.end, group.barline)
        })
        .collect();
    spans.sort_by_key(|&(first, end, _)| (first, std::cmp::Reverse(end)));
    spans
}

fn group(first: usize, end: usize) -> PartGroup {
    PartGroup {
        first,
        end,
        symbol: GroupSymbol::Bracket,
        barline: true,
        ..PartGroup::default()
    }
}

#[test]
fn rule_builds_a_quartet_one_by_one() {
    let mut score = one(Violin, English);
    add(&mut score, Cello);
    add(&mut score, Violin);
    // The bracket over the violins is the one it was, however the one around
    // it grows.
    let pair = |score: &Score| {
        let pair = score.groups.iter().find(|group| group.len() == 2);
        pair.expect("the violins are bracketed").id
    };
    let had = pair(&score);
    add(&mut score, Viola);
    assert_eq!(names(&score), ["Violin I", "Violin II", "Viola", "Cello"]);
    assert_eq!(shorts(&score), ["Vln. I", "Vln. II", "Vla.", "Vc."]);
    assert_eq!(brackets(&score.groups), [(0, 4, true), (0, 2, true)]);
    assert_eq!(pair(&score), had);
    add(&mut score, DoubleBass);
    assert_eq!(brackets(&score.groups), [(0, 5, true), (0, 2, true)]);
    remove(&mut score, 4);
    assert_eq!(pair(&score), had);
}

#[test]
fn rule_puts_a_flute_above_a_piano() {
    let mut score = one(Piano, English);
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute", "Piano"]);
    assert_eq!(score.groups, []);
}

#[test]
fn rule_puts_a_cello_above_the_piano_in_small_scores() {
    let mut score = one(Piano, English);
    add(&mut score, Cello);
    assert_eq!(names(&score), ["Cello", "Piano"]);

    // Flutes above a piano stand in both orders, so the number of parts the
    // score comes to decides.
    for (flutes, place) in [(7, 7), (8, 9)] {
        let mut score = one(Piano, English);
        for _ in 0..flutes {
            add(&mut score, Flute);
        }
        add(&mut score, Cello);
        assert_eq!(names(&score)[place], "Cello", "{flutes} flutes");
    }
}

#[test]
fn rule_keeps_the_order_the_parts_stand_in() {
    // Strings above the percussion is the order of chamber music.
    let mut score = one(Violin, English);
    add(&mut score, Timpani);
    add(&mut score, Harp);
    assert_eq!(names(&score), ["Violin", "Harp", "Timpani"]);

    // Below them it is that of a full score, however few the parts are.
    let mut score = one(Violin, English);
    edit(&mut score, |score, language| {
        parts::put_in(score, 0, new_part(Timpani, language), &HashSet::new());
    });
    add(&mut score, Harp);
    assert_eq!(names(&score), ["Timpani", "Harp", "Violin"]);

    // A part without an instrument is passed over, and stays on top where the
    // new one ranks above all the others.
    let mut score = written(&[("Melody", Voice), ("Piano", Piano)]);
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Melody", "Flute", "Piano"]);

    // A staff for no instrument has no place of its own.
    assert_eq!(rules::placed_in(&score, TrebleStaff, None), 3);
}

#[test]
fn rule_takes_a_wordless_bass_for_the_string_bass() {
    let mut score = written(&[("Cello", Cello), ("Bass", Bass)]);
    score.parts[1].transpose = None;
    assert_eq!(rules::instrument_of(&score, 1), Some(DoubleBass));
    add(&mut score, Viola);
    assert_eq!(names(&score), ["Viola", "Cello", "Bass"]);
}

#[test]
fn rule_out_of_order_goes_below_the_selected() {
    let mut score = one(Flute, English);
    for instrument in [Oboe, ClarinetBFlat, Horn, Bassoon] {
        append(&mut score, new_part(instrument, English));
    }
    let oboe = score.parts[1].id;
    assert_eq!(rules::placed_in(&score, Tuba, Some(oboe)), 2);
    assert_eq!(rules::placed_in(&score, Tuba, Some(Id::default())), 5);
    add_below(&mut score, Tuba, Some(oboe));
    assert_eq!(
        names(&score),
        [
            "Flute",
            "Oboe",
            "Tuba",
            "Clarinet in B♭",
            "Horn in F",
            "Bassoon"
        ]
    );
}

/// The parts of a sample, each with the instrument its name has to be read as,
/// and its groups.
fn finale(names: &[(&str, Instrument)], spans: &[(usize, usize)]) -> Score {
    let mut score = written(names);
    score.groups = spans
        .iter()
        .map(|&(first, end)| group(first, end))
        .collect();
    score.assign_ids();
    for (at, &(name, instrument)) in names.iter().enumerate() {
        assert_eq!(rules::instrument_of(&score, at), Some(instrument), "{name}");
    }
    score
}

#[test]
fn rule_brackets_equal_finales() {
    let samples = [
        // String quartet.
        finale(
            &[
                ("Violin I", Violin),
                ("Violin II", Violin),
                ("Viola", Viola),
                ("Cello", Cello),
            ],
            &[(0, 4), (0, 2)],
        ),
        // String quintet.
        finale(
            &[
                ("Violin I", Violin),
                ("Violin II", Violin),
                ("Viola", Viola),
                ("Cello", Cello),
                ("Bass", DoubleBass),
            ],
            &[(0, 5), (0, 2)],
        ),
        // Brass quintet.
        finale(
            &[
                ("1st B♭ Trumpet", TrumpetBFlat),
                ("2nd B♭ Trumpet", TrumpetBFlat),
                ("Horn in F", Horn),
                ("Trombone", Trombone),
                ("Tuba", Tuba),
            ],
            &[(0, 5), (0, 2)],
        ),
        // Wind quintet.
        finale(
            &[
                ("Flute", Flute),
                ("Oboe", Oboe),
                ("Clarinet in B♭", ClarinetBFlat),
                ("Horn in F", Horn),
                ("Bassoon", Bassoon),
            ],
            &[(0, 5)],
        ),
        // Jazz band.
        finale(
            &[
                ("Alto Sax", AltoSax),
                ("Alto Sax", AltoSax),
                ("Tenor Sax", TenorSax),
                ("Tenor Sax", TenorSax),
                ("Baritone Sax", BaritoneSax),
                ("B♭ Trumpet", TrumpetBFlat),
                ("B♭ Trumpet", TrumpetBFlat),
                ("B♭ Trumpet", TrumpetBFlat),
                ("B♭ Trumpet", TrumpetBFlat),
                ("Trombone", Trombone),
                ("Trombone", Trombone),
                ("Trombone", Trombone),
                ("Trombone", Trombone),
                ("Guitar", Guitar),
                ("Piano", Piano),
                ("Acoustic Bass", DoubleBass),
                ("Drum Set", DrumSet),
            ],
            &[(0, 5), (0, 2), (2, 4), (5, 13), (5, 9), (9, 13)],
        ),
    ];
    for mut score in samples {
        // The double bass of the quintet states how it transposes.
        for part in &mut score.parts {
            if part.name.as_deref() == Some("Bass") {
                part.transpose = DoubleBass.row().transpose;
            }
        }
        let rule = rules::brackets(&score);
        assert_eq!(
            brackets(&rule),
            brackets(&score.groups),
            "{:?}",
            names(&score)
        );
        // So an edit makes them anew.
        remove(&mut score, 0);
        assert_eq!(brackets(&score.groups), brackets(&rules::brackets(&score)));
    }
}

#[test]
fn rule_brackets_sections_from_ten_parts() {
    let mut score = one(Flute, English);
    for instrument in [Flute, AltoSax, Horn, Horn, Timpani, Piano, Violin, Cello] {
        add(&mut score, instrument);
    }
    assert_eq!(
        names(&score),
        [
            "Flute 1",
            "Flute 2",
            "Alto Saxophone",
            "Horn in F 1",
            "Horn in F 2",
            "Violin",
            "Cello",
            "Piano",
            "Timpani"
        ]
    );
    let small = [(0, 7, true), (0, 2, true), (3, 5, true)];
    assert_eq!(brackets(&score.groups), small);
    add(&mut score, Glockenspiel);
    // Woodwinds with the saxophone; brass; strings; percussion. The piano has
    // none.
    assert_eq!(
        brackets(&score.groups),
        [
            (0, 3, true),
            (0, 2, true),
            (3, 5, true),
            (5, 7, true),
            (8, 10, true),
        ]
    );
    remove(&mut score, 9);
    assert_eq!(brackets(&score.groups), small);
}

#[test]
fn rule_brackets_voices_without_bar_lines() {
    let mut score = one(Piano, English);
    for instrument in [Bass, Soprano, Tenor, Alto, Soprano] {
        add(&mut score, instrument);
    }
    assert_eq!(
        names(&score),
        ["Soprano 1", "Soprano 2", "Alto", "Tenor", "Bass", "Piano"]
    );
    assert_eq!(brackets(&score.groups), [(0, 5, false), (0, 2, false)]);
}

#[test]
fn rule_leaves_other_brackets() {
    let quartet = || {
        let mut score = one(Violin, English);
        for instrument in [Violin, Viola, Cello] {
            add(&mut score, instrument);
        }
        score
    };
    let others: [fn(&mut Vec<PartGroup>); 6] = [
        |groups| groups[0].barline = false,
        |groups| groups[0].symbol = GroupSymbol::Brace,
        |groups| groups[0].name = Some("Strings".to_owned()),
        |groups| groups.truncate(1),
        |groups| groups.clear(),
        // A file may say a bracket several times over.
        |groups| {
            let again = PartGroup {
                id: Id::default(),
                ..groups[0].clone()
            };
            groups.push(again);
        },
    ];
    for other in others {
        let mut score = quartet();
        other(&mut score.groups);
        score.assign_ids();
        let mut stretched = score.clone();
        parts::put_in(
            &mut stretched,
            2,
            new_part(Violin, English),
            &HashSet::new(),
        );
        stretched.assign_ids();
        edit(&mut score, |score, language| {
            parts::put_in(score, 2, new_part(Violin, language), &HashSet::new());
        });
        assert_eq!(score.groups, stretched.groups);
    }

    // A brace of the file over two parts of one staff.
    let mut score = written(&[("Horn 1 2", Horn), ("Horn 3 4", Horn)]);
    score.groups = vec![PartGroup {
        symbol: GroupSymbol::Brace,
        name: Some("Horns in F".to_owned()),
        ..group(0, 2)
    }];
    score.assign_ids();
    let held = score.groups.clone();
    add(&mut score, Tuba);
    assert_eq!(score.groups, held);
}

#[test]
fn rule_numbers_the_second_and_frees_the_last() {
    let mut score = one(Flute, English);
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute 1", "Flute 2"]);
    assert_eq!(shorts(&score), ["Fl. 1", "Fl. 2"]);
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute 1", "Flute 2", "Flute 3"]);
    remove(&mut score, 0);
    assert_eq!(names(&score), ["Flute 1", "Flute 2"]);
    remove(&mut score, 1);
    assert_eq!(names(&score), ["Flute"]);
    assert_eq!(shorts(&score), ["Fl."]);

    // A third violin put in between the two, and the first taken out.
    let mut score = one(Violin, English);
    add(&mut score, Violin);
    let second = score.parts[1].id;
    edit(&mut score, |score, language| {
        parts::put_in(score, 1, new_part(Violin, language), &HashSet::new());
    });
    assert_eq!(names(&score), ["Violin I", "Violin II", "Violin III"]);
    assert_eq!(score.parts[2].id, second);
    remove(&mut score, 0);
    assert_eq!(names(&score), ["Violin I", "Violin II"]);
    assert_eq!(score.parts[1].id, second);
}

#[test]
fn rule_leaves_other_names() {
    for held in [
        ["Violin", "Violin I"],
        ["Violino I", "Violin"],
        ["violino I", "violino II"],
        ["Violin 1", "Violin 2"],
        ["1st Violin", "2nd Violin"],
    ] {
        let mut score = written(&held.map(|name| (name, Violin)));
        add(&mut score, Violin);
        assert_eq!(names(&score), [held[0], held[1], "Violin"], "{held:?}");
        remove(&mut score, 0);
        assert_eq!(names(&score), [held[1], "Violin"], "{held:?}");
    }

    // Each in a language of its own, but both as the rule writes them.
    let mut score = written(&[("Violino I", Violin), ("Violin II", Violin)]);
    shift(&mut score, 1, 0);
    assert_eq!(names(&score), ["Violin I", "Violino II"]);

    // Two horns on each of two staves.
    let mut score = written(&[("Horn 1 2", Horn), ("Horn 3 4", Horn)]);
    add(&mut score, Horn);
    assert_eq!(names(&score), ["Horn 1 2", "Horn 3 4", "Horn in F"]);

    // A printed form of its own.
    let mut score = written(&[("Flute", Flute), ("Oboe", Oboe)]);
    score.parts[0].name_display = Some("Flute\nsolo".to_owned());
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute", "Flute", "Oboe"]);

    // Names and short names follow apart.
    let mut score = one(Flute, English);
    score.parts[0].abbreviation = Some("Flt.".to_owned());
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute 1", "Flute 2"]);
    assert_eq!(shorts(&score), ["Flt.", "Fl."]);
    let mut score = one(Flute, English);
    score.parts[0].name = Some("Melody".to_owned());
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Melody", "Flute"]);
    assert_eq!(shorts(&score), ["Fl. 1", "Fl. 2"]);
}

#[test]
fn rule_moving_swaps_the_numbers() {
    let mut score = one(Violin, English);
    add(&mut score, Violin);
    add(&mut score, Viola);
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    shift(&mut score, 1, 0);
    assert_eq!(names(&score), ["Violin I", "Violin II", "Viola"]);
    assert_eq!(shorts(&score), ["Vln. I", "Vln. II", "Vla."]);
    assert_eq!(score.parts[0].id, ids[1]);
    assert_eq!(brackets(&score.groups), [(0, 3, true), (0, 2, true)]);
    shift(&mut score, 0, 2);
    assert_eq!(names(&score), ["Violin I", "Viola", "Violin II"]);
    assert_eq!(brackets(&score.groups), [(0, 3, true)]);
}

#[test]
fn rule_second_part_gives_the_only_one_its_short_name() {
    // A name that is the table's: the short one comes, and both are numbered.
    let mut score = written(&[("Violin", Violin)]);
    add(&mut score, Violin);
    assert_eq!(names(&score), ["Violin I", "Violin II"]);
    assert_eq!(shorts(&score), ["Vln. I", "Vln. II"]);

    // In the language of the name, whatever is added.
    let mut score = written(&[("Violoncello", Cello)]);
    add(&mut score, Flute);
    assert_eq!(shorts(&score), ["Fl.", "Vc."]);

    // Not for a name of one's own, or one that carries a number already.
    // Nothing tells the order about "Melody", so the flute goes below it.
    for (name, expected) in [("Melody", ["?", "Fl."]), ("Violin 1", ["Fl.", "?"])] {
        let mut score = written(&[(name, Violin)]);
        add(&mut score, Flute);
        assert_eq!(shorts(&score), expected, "{name}");
    }
}

#[test]
fn rule_shows_a_hidden_single_name() {
    let mut score = one(Piano, English);
    score.parts[0].print_name = false;
    score.parts[0].print_abbreviation = false;
    add(&mut score, Flute);
    assert!(score.parts[1].print_name && score.parts[1].print_abbreviation);

    // A name of the file's own is shown too.
    let mut score = written(&[("Melody", Voice)]);
    score.parts[0].print_name = false;
    add(&mut score, Piano);
    assert_eq!(names(&score), ["Melody", "Piano"]);
    assert!(score.parts[0].print_name);

    // A short name alone left out stays out.
    let mut score = one(Piano, English);
    score.parts[0].print_abbreviation = false;
    add(&mut score, Flute);
    assert!(!score.parts[1].print_abbreviation);

    // A nameless grand staff is a piano, and is told from a second one.
    let nameless = || {
        let mut score = Score::blank(&Blank::of(Piano));
        score.parts[0].print_name = false;
        score
    };
    let mut score = nameless();
    add(&mut score, Flute);
    assert_eq!(names(&score), ["Flute", "Piano"]);
    assert_eq!(shorts(&score), ["Fl.", "Pno."]);
    let mut score = nameless();
    add(&mut score, Piano);
    assert_eq!(names(&score), ["Piano 1", "Piano 2"]);
    assert_eq!(shorts(&score), ["Pno. 1", "Pno. 2"]);

    // While the score has one part it stays nameless.
    let mut score = nameless();
    edit(&mut score, |_, _| {});
    assert_eq!(names(&score), ["?"]);

    // A staff for no instrument gets no name.
    let mut score = Score::blank(&Blank::of(TrebleStaff));
    add(&mut score, Flute);
    assert_eq!(names(&score), ["?", "Flute"]);
}

#[test]
fn rule_follows_the_scores_language() {
    let held = |names: &[&str], setting| {
        let held: Vec<_> = names.iter().map(|name| (*name, Flute)).collect();
        rules::name_language(&written(&held), None, setting)
    };
    assert_eq!(held(&["フルート", "Melody"], English), Japanese);
    assert_eq!(held(&["Violino II"], Japanese), Italian);
    // A name equal in several counts for each.
    assert_eq!(held(&["Oboe"], Italian), Italian);
    assert_eq!(held(&["Oboe"], Japanese), English);
    assert_eq!(held(&["Oboe", "Flauto"], English), Italian);
    // Of no language, or of more than one.
    assert_eq!(held(&["Melody"], Japanese), Japanese);
    assert_eq!(held(&["Flute", "Flauto"], Japanese), Japanese);

    // Short names tell nothing.
    let mut score = written(&[("Contrabass", DoubleBass), ("Violin", Violin)]);
    score.parts[0].abbreviation = Some("Cb.".to_owned());
    assert_eq!(rules::name_language(&score, None, Japanese), English);

    let mut score = one(Flute, Japanese);
    add(&mut score, Flute);
    add(&mut score, Violin);
    assert_eq!(names(&score), ["フルート 1", "フルート 2", "ヴァイオリン"]);
    assert_eq!(shorts(&score), ["Fl. 1", "Fl. 2", "Vln."]);

    // A nameless part takes the setting's.
    let mut score = Score::blank(&Blank::of(Piano));
    let followed = rules::follows(&score);
    let language = rules::name_language(&score, None, Italian);
    append(&mut score, new_part(Flute, language));
    rules::dressed(&mut score, &followed, language);
    assert_eq!(names(&score), ["Pianoforte", "Flauto"]);
}

#[test]
fn rule_numbered_names_read_as_their_instrument() {
    for row in Instrument::all() {
        let instrument = row.instrument;
        if matches!(instrument, TrebleStaff | BassStaff) {
            continue;
        }
        for name in row.names {
            for number in 1..=6 {
                let text = instrument.numbered(name, number);
                assert_eq!(
                    Instrument::from_name(&text, row.transpose),
                    Some(instrument),
                    "{text}"
                );
                assert!(instrument.exact_names(&text, false).next().is_some());
            }
        }
    }
}

/// The ensembles of File > New whose parts stand in one of the two orders, or
/// come to stand so however they are put in.
const ENSEMBLES: &[&[Instrument]] = &[
    &[Piano],
    &[Voice, Piano],
    &[Flute, Piano],
    &[Violin, Violin, Viola, Cello],
    &[Violin, Cello, Piano],
    &[Soprano, Alto, Tenor, Bass],
    &[Soprano, Alto, Tenor, Bass, Piano],
    &[Voice, ElectricGuitar, Piano, ElectricBass, DrumSet],
    &[
        Piccolo,
        Flute,
        Flute,
        Oboe,
        ClarinetBFlat,
        ClarinetBFlat,
        ClarinetBFlat,
        BassClarinet,
        Bassoon,
        AltoSax,
        AltoSax,
        TenorSax,
        BaritoneSax,
        Horn,
        Horn,
        TrumpetBFlat,
        TrumpetBFlat,
        TrumpetBFlat,
        Trombone,
        Trombone,
        Trombone,
        Euphonium,
        Tuba,
        Timpani,
        Glockenspiel,
        Percussion,
        Percussion,
    ],
];

#[test]
fn rule_builds_ensembles_in_any_order() {
    let mut seed = 1_u64;
    let mut below = |end: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % end
    };
    for &ensemble in ENSEMBLES {
        // As a new document is made: in the order given, then dressed.
        let mut whole = one(ensemble[0], English);
        let followed = rules::follows(&whole);
        for &instrument in &ensemble[1..] {
            append(&mut whole, new_part(instrument, English));
        }
        rules::dressed(&mut whole, &followed, English);

        for _ in 0..40 {
            let mut left = ensemble.to_vec();
            let mut score = one(left.swap_remove(below(left.len())), English);
            while !left.is_empty() {
                add(&mut score, left.swap_remove(below(left.len())));
            }
            assert_eq!(names(&score), names(&whole));
            assert_eq!(shorts(&score), shorts(&whole));
            assert_eq!(brackets(&score.groups), brackets(&whole.groups));
        }
    }
}
