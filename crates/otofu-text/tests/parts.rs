//! The header, `part` and `group` lines of a script carried out on a score.

use otofu_document::{Document, Sound};
use otofu_font::SmuflFont;
use otofu_model::{
    Clef, Duration, Event, GroupSymbol, Id, Instrument, NoteValue, Score, Spanner, SpannerKind,
    Transpose,
};
use otofu_session::Parts;
use otofu_text::{Finding, Outcome, edit_text, from_text, show};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! font_or_skip {
    () => {
        if otofu_font::assets_dir().is_none() {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return;
        }
    };
}

fn built(text: &str) -> Document {
    let score = from_text(text).unwrap_or_else(|findings| panic!("{}\n{text}", said(&findings)));
    Document::new(score, Default::default())
}

fn said(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn tried(document: &Document, script: &str) -> Result<Outcome, Vec<Finding>> {
    edit_text(document.clone(), script, font().expect("assets"))
}

/// The outcome of a script that is sound, on a document that still opens and
/// lacks no sign.
fn edited(document: &Document, script: &str) -> Outcome {
    let outcome =
        tried(document, script).unwrap_or_else(|findings| panic!("{}\n{script}", said(&findings)));
    let score = &outcome.document.score;
    let problems = otofu_document::lint(score);
    assert!(problems.is_empty(), "{problems:?}\n{script}");
    let errors: Vec<Finding> = otofu_text::check(score)
        .into_iter()
        .filter(|finding| finding.severity == otofu_text::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{}\n{script}", said(&errors));
    outcome
}

fn refused(document: &Document, script: &str) -> Vec<Finding> {
    match tried(document, script) {
        Ok(_) => panic!("not refused:\n{script}"),
        Err(findings) => findings,
    }
}

fn shown(document: &Document) -> String {
    let score = &document.score;
    show(score, 0..score.measure_count(), &[])
}

fn runs(outcome: &Outcome) -> Vec<(usize, usize)> {
    outcome
        .changed
        .iter()
        .map(|run| (run.start, run.end))
        .collect()
}

fn notes(outcome: &Outcome) -> Vec<String> {
    outcome.notes.iter().map(ToString::to_string).collect()
}

/// Everything of a part, its ids among it.
fn exact(score: &Score, part: usize) -> String {
    format!("{:?}", score.parts[part])
}

fn groups(score: &Score) -> Vec<(GroupSymbol, usize, usize, Option<&str>)> {
    score
        .groups
        .iter()
        .map(|group| (group.symbol, group.first, group.end, group.name.as_deref()))
        .collect()
}

/// A pickup, two keys, a repeat with endings, and marks over the top staff.
const SONG: &str = r#"part V "Voice" short="V."
part P "Piano" clefs=treble,bass short="Pno."
bar 0 short key=G time=3/4 tempo="Andante" metronome=4:72
V: D4/4
P.1: r/4
bar 1 repeat=start rehearsal="A"
V: G4/2 A4/4
P.1: [B3 D4]/2.
P.2: G2/2.
P.1 chords: G@1
bar 2 ending=1 repeat=end
V: B4/2.
bar 3 ending=2
V: G4/2.
bar 4 key=F time=2/4 line=double sign=fine
V: F4/2
bar 5
"#;

#[test]
fn a_new_part_rests_in_every_bar() {
    font_or_skip!();
    let before = built(SONG);
    let outcome = edited(&before, "part Vc \"Cello\" clefs=bass\n");
    let score = &outcome.document.score;
    assert_eq!(score.parts.len(), 3);
    let cello = &score.parts[2];
    assert_eq!(cello.name.as_deref(), Some("Cello"));
    assert_eq!(cello.source_id, "Vc");
    let top = &score.parts[0].staves[0].measures;
    for (made, top) in cello.staves[0].measures.iter().zip(top) {
        assert_eq!(made.number, top.number);
        assert_eq!(made.attributes.time, top.attributes.time);
        assert_eq!(made.attributes.key, top.attributes.key);
        assert_eq!(made.left_barline, top.left_barline);
        assert_eq!(made.right_barline, top.right_barline);
        assert_eq!(made.ending_start, top.ending_start);
        assert_eq!(made.ending_stop, top.ending_stop);
        let events: Vec<&Event> = made.voices.iter().flat_map(|voice| &voice.events).collect();
        assert!(events.iter().all(|event| matches!(event, Event::Rest(_))));
    }
    for part in 0..2 {
        assert_eq!(exact(score, part), exact(&before.score, part));
    }
    // A part that only rests changes no bar.
    assert!(outcome.changed.is_empty());
    let text = shown(&outcome.document);
    assert!(text.contains("Vc: r/4\n"), "{text}");
    assert!(text.contains("Vc: r/bar\n"), "{text}");

    // The same script writes into it, in the pickup and in a full bar.
    let outcome = edited(
        &before,
        "part Vc \"Cello\" clefs=bass\nbar 0\nVc: D3/4\nbar 1\nVc: G2/2.\n",
    );
    assert_eq!(runs(&outcome), [(0, 2)]);
    assert!(shown(&outcome.document).contains("Vc: D3/4\n"));
}

#[test]
fn a_new_part_rests_a_whole_bar_where_one_lacks_something() {
    font_or_skip!();
    let mut before = built("part A\npart B\nbar 1\nbar 2\nA: C4/1\nbar 3\n");
    let held = &mut before.score.parts[0].staves[0].measures[1].voices[0].events[0];
    match held {
        Event::Chord(chord) => chord.duration = Duration::new(NoteValue::Half),
        Event::Rest(_) => unreachable!("the bar was written with a note"),
    }
    let outcome = tried(&before, "part C\n").expect("the edit is sound");
    let new = &outcome.document.score.parts[2].staves[0].measures[1];
    assert_eq!(new.voices[0].events[0].duration(), Duration::Measure);
    let lacking: Vec<Option<String>> = otofu_text::check(&outcome.document.score)
        .into_iter()
        .filter(|finding| finding.code == "bar-short")
        .map(|finding| finding.part)
        .collect();
    assert_eq!(lacking, [Some("A".to_string())]);
}

#[test]
fn a_new_part_before_another_shifts_the_groups() {
    font_or_skip!();
    let before = built(
        "part A\npart B\npart C\npart D\ngroup bracket A-C \"Strings\"\nbar 1\nA: C5/1\n\
         bar 2\n",
    );
    let group = |script: &str| {
        let outcome = edited(&before, script);
        let score = outcome.document.score.clone();
        (score.groups[0].first, score.groups[0].end)
    };
    // Before the first of the group, inside it, after its last and at the end.
    assert_eq!(group("part N before=A\n"), (1, 4));
    assert_eq!(group("part N before=B\n"), (0, 4));
    assert_eq!(group("part N before=D\n"), (0, 3));
    assert_eq!(group("part N\n"), (0, 3));

    let findings = refused(&before, "part N before=X\n");
    assert_eq!(findings[0].code, "part-unknown");
}

#[test]
fn removing_a_part_drops_its_sound_and_layout() {
    font_or_skip!();
    let mut before = built("part A \"A\"\npart B \"B\"\npart C \"C\"\nbar 1\nB: C5/1\n");
    let ids: Vec<Id> = before.score.parts.iter().map(|part| part.id).collect();
    for &id in &ids[..2] {
        before.sounds.push(Sound {
            program: Some(40),
            ..Sound::new(id)
        });
        before.part_layouts.push(before.options.for_part(id));
    }
    before.options.parts = Parts::Only(vec![ids[1]]);

    let outcome = edited(&before, "part B none\n");
    let after = &outcome.document;
    assert_eq!(after.sounds, [before.sounds[0]]);
    assert_eq!(after.part_layouts, [before.part_layouts[0].clone()]);
    // Nothing is left of what was shown, so all of it is.
    assert_eq!(after.options.parts, Parts::All);
    assert_eq!(
        notes(&outcome),
        [
            "hint lost: B: the instrument and volume chosen for it",
            "hint lost: B: the page settings of its own part",
        ]
    );

    // A new part does not take what was chosen for one that went, and shows
    // where only some are.
    before.options.parts = Parts::Only(vec![ids[0]]);
    let outcome = edited(&before, "part B none\npart B \"B\"\n");
    let after = &outcome.document;
    let new = after.score.parts[2].id;
    assert!(!ids.contains(&new));
    assert_eq!(after.sounds, [before.sounds[0]]);
    assert_eq!(after.options.parts, Parts::Only(vec![ids[0], new]));
}

#[test]
fn a_transposing_part_gets_its_key() {
    font_or_skip!();
    let before = built("part P\nbar 1 key=Eb\nP: Eb4/1\nbar 2\nbar 3 key=E\nbar 4 key=C\n");
    let outcome = edited(&before, "part Cl \"Clarinet\" sounds=-M2\n");
    let keys = |document: &Document, part: usize| -> Vec<Option<i8>> {
        document.score.parts[part].staves[0]
            .measures
            .iter()
            .map(|measure| measure.attributes.key.as_ref().and_then(|key| key.fifths()))
            .collect()
    };
    assert_eq!(
        keys(&outcome.document, 1),
        [Some(-1), None, Some(6), Some(2)]
    );
    assert_eq!(keys(&outcome.document, 0), keys(&before, 0));

    // Where no staff states a key, C major is one all the same.
    let plain = built("part P\nbar 1\nP: C4/1\n");
    let mut plain_keyless = plain.clone();
    plain_keyless.score.parts[0].staves[0].measures[0]
        .attributes
        .key = None;
    let outcome = edited(&plain_keyless, "part Cl sounds=-M2\n");
    assert_eq!(keys(&outcome.document, 1), [Some(2)]);
}

#[test]
fn renaming_keeps_the_music() {
    font_or_skip!();
    let mut before = built(SONG);
    before.score.parts[0].name_display = Some("Voice\n(high)".to_string());
    before.score.parts[0].print_name = false;
    let outcome = edited(&before, "part V \"Vocals\" short=\"Vo.\"\n");
    let part = &outcome.document.score.parts[0];
    assert_eq!(part.name.as_deref(), Some("Vocals"));
    assert_eq!(part.abbreviation.as_deref(), Some("Vo."));
    assert_eq!(part.name_display, None);
    assert!(part.print_name);
    assert_eq!(part.id, before.score.parts[0].id);
    assert_eq!(part.staves, before.score.parts[0].staves);
    assert_eq!(exact(&outcome.document.score, 1), exact(&before.score, 1));
    assert!(outcome.changed.is_empty());
    assert_ne!(outcome.document, before);
}

#[test]
fn what_show_writes_of_the_header_changes_nothing() {
    font_or_skip!();
    let before = built(
        "title \"T\"\ncomposer \"C\"\npart A \"One\" clefs=treble short=\"1\"\n\
         part B sounds=-M9\npart P clefs=treble,bass\ngroup bracket A-B \"Winds\"\n\
         group brace A-B\nbar 1\n",
    );
    // A clef with no name is written as treble, and stays what it is.
    let mut before = before;
    before.score.parts[0].staves[0].measures[0].attributes.clef = Some(Clef {
        line: 1,
        ..Clef::ALTO
    });
    let header = shown(&before);
    let header = &header[..header.find("bar ").unwrap()];
    let outcome = edited(&before, header);
    assert_eq!(outcome.document.to_file(), before.to_file());
    assert!(outcome.notes.is_empty(), "{:?}", notes(&outcome));
}

#[test]
fn titles_are_set_and_taken_off() {
    font_or_skip!();
    let before = built("title \"Old\"\npart P\nbar 1\n");
    let outcome = edited(
        &before,
        "title \"A \"\"new\"\" one\"\nsubtitle \"For two\"\n",
    );
    let info = &outcome.document.score.info;
    assert_eq!(info.title.as_deref(), Some("A \"new\" one"));
    assert_eq!(info.subtitle.as_deref(), Some("For two"));
    assert!(outcome.changed.is_empty());
    for script in ["title none\n", "title \"\"\n"] {
        assert_eq!(edited(&before, script).document.score.info.title, None);
    }
}

#[test]
fn a_new_clef_leaves_the_pitches() {
    font_or_skip!();
    let before = built(
        "part Va \"Viola\"\nbar 1 key=D\nVa: C#4/2 D4\nbar 2\nVa: clef=bass E3/1\nbar 3\n\
         Va: clef=treble F#4/1\n",
    );
    let outcome = edited(&before, "part Va clefs=alto\n");
    let text = shown(&outcome.document);
    assert!(text.contains("part Va \"Viola\" clefs=alto\n"), "{text}");
    assert!(text.contains("Va: C#4/2 D4\n"), "{text}");
    // Later changes of clef stay.
    assert!(text.contains("Va: clef=bass E3/1\n"), "{text}");
    assert!(text.contains("Va: clef=treble F#4/1\n"), "{text}");
    assert_eq!(runs(&outcome), [(0, 1)]);

    let findings = refused(&before, "part Va clefs=percussion\n");
    assert!(findings[0].message.contains("percussion"));
}

#[test]
fn a_new_transposition_keeps_the_sound() {
    font_or_skip!();
    let before = built(
        "part Fl \"Flute\"\npart Cl \"Clarinet\"\nbar 1 key=D\nCl: E4/4 F#4 C#4= A4\n\
         Cl chords: D@1 A7@3\nbar 2 key=F#\nCl: B4/2 A#4\nbar 3\nCl: [C#4? E#4]/1\n",
    );
    let outcome = edited(&before, "part Cl sounds=-M2\n");
    let text = shown(&outcome.document);
    assert!(text.contains("Cl: F#4/4 G#4 D#4= B4\n"), "{text}");
    assert!(text.contains("Cl chords: E@1 B7@3\n"), "{text}");
    // Concert F sharp is written in A flat, eight sharps being no key.
    assert!(text.contains("Cl: Db5/2 C5\n"), "{text}");
    assert_eq!(
        outcome.document.score.parts[1].staves[0].measures[1]
            .attributes
            .key
            .as_ref()
            .and_then(|key| key.fifths()),
        Some(-4),
        "{text}"
    );
    // A reminder stays one.
    assert!(text.contains("Cl: [Eb4? G4]/1\n"), "{text}");
    assert_eq!(exact(&outcome.document.score, 0), exact(&before.score, 0));
    assert_eq!(notes(&outcome)[0].split(':').next(), Some("hint respelled"));

    let back = edited(&outcome.document, "part Cl sounds=+P1\n");
    assert_eq!(back.document.score.parts[1].transpose, None);
    let text = shown(&back.document);
    assert!(text.contains("Cl: E4/4 F#4 C#4= A4\n"), "{text}");
    assert!(text.contains("Cl: B4/2 A#4\n"), "{text}");
}

#[test]
fn the_marks_of_the_bar_stay_on_the_top_staff() {
    font_or_skip!();
    let before = built(SONG);
    let marks = |document: &Document| -> Vec<String> {
        shown(document)
            .lines()
            .filter(|line| line.starts_with("bar "))
            .map(str::to_string)
            .collect()
    };
    let on_top = |document: &Document| {
        document.score.parts[0].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .flat_map(Event::directions)
            .filter(|direction| !matches!(direction.kind, otofu_model::DirectionKind::Harmony(_)))
            .count()
    };

    let above = edited(&before, "part Fl \"Flute\" before=V\n");
    assert_eq!(marks(&above.document), marks(&before));
    assert_eq!(on_top(&above.document), on_top(&before));

    let without = edited(&above.document, "part Fl none\n");
    assert_eq!(marks(&without.document), marks(&before));
    assert_eq!(exact(&without.document.score, 0), exact(&before.score, 0));
    assert_eq!(exact(&without.document.score, 1), exact(&before.score, 1));

    let without = edited(&before, "part V none\n");
    assert_eq!(marks(&without.document), marks(&before));
    assert_eq!(on_top(&without.document), on_top(&before));
}

#[test]
fn before_moves_a_part() {
    font_or_skip!();
    let before = built(SONG);
    let marks = |document: &Document| -> Vec<String> {
        shown(document)
            .lines()
            .filter(|line| line.starts_with("bar "))
            .map(str::to_string)
            .collect()
    };
    let ids = |document: &Document| -> Vec<Id> {
        document.score.parts.iter().map(|part| part.id).collect()
    };
    let [voice, piano] = [0, 1].map(|at| before.score.parts[at].id);

    // The part comes to the top, and what stands over the score with it.
    let outcome = edited(&before, "part P before=V\n");
    let after = &outcome.document;
    assert_eq!(ids(after), [piano, voice]);
    assert_eq!(marks(after), marks(&before));
    let over = |document: &Document, part: usize| {
        document.score.parts[part].staves[0]
            .measures
            .iter()
            .flat_map(|measure| &measure.voices)
            .flat_map(|voice| &voice.events)
            .flat_map(Event::directions)
            .filter(|direction| !matches!(direction.kind, otofu_model::DirectionKind::Harmony(_)))
            .count()
    };
    assert_eq!(over(after, 0), over(&before, 0));
    assert_eq!(over(after, 1), 0);

    // And back, ids and all.
    let back = edited(after, "part V before=P\n").document;
    for part in 0..2 {
        assert_eq!(exact(&back.score, part), exact(&before.score, part));
    }

    // With the other lines of the part, and the others called as before.
    let mut unnamed = built("part A\npart B\npart C\nbar 1\nA: C4/1\nB: D4/1\nC: E4/1\n");
    for part in &mut unnamed.score.parts {
        part.source_id = String::new();
    }
    let outcome = edited(&unnamed, "part P3 \"Third\" before=P1\nbar 1\nP2: F4/1\n");
    let text = shown(&outcome.document);
    assert!(text.contains("P3: E4/1\nP1: C4/1\nP2: F4/1\n"), "{text}");
    assert_eq!(
        outcome.document.score.parts[0].name.as_deref(),
        Some("Third")
    );

    // A group the part leaves with one part goes, and is said.
    let grouped = built("part A\npart B\npart C\ngroup bracket A-B\nbar 1\n");
    let outcome = edited(&grouped, "part A before=none\n");
    assert!(outcome.document.score.groups.is_empty());
    assert_eq!(
        notes(&outcome),
        ["hint lost: the bracket over A-B, which is left with one part"]
    );
}

#[test]
fn before_none_puts_it_last() {
    font_or_skip!();
    let before = built(SONG);
    let [voice, piano] = [0, 1].map(|at| before.score.parts[at].id);
    let outcome = edited(&before, "part V before=none\n");
    let score = &outcome.document.score;
    let ids: Vec<Id> = score.parts.iter().map(|part| part.id).collect();
    assert_eq!(ids, [piano, voice]);
    // Where it stands already is no move.
    assert_eq!(
        edited(&before, "part P before=none\n").document.to_file(),
        before.to_file()
    );
    // A part that comes in goes last by it too.
    let outcome = edited(&before, "part Vc before=none\n");
    assert_eq!(outcome.document.score.parts[2].source_id, "Vc");
}

#[test]
fn a_group_line_takes_the_place_of_those_within_it() {
    font_or_skip!();
    let before = built("part A\npart B\npart C\ngroup bracket A-B \"Violins\"\nbar 1\nA: C5/1\n");
    use GroupSymbol::{Brace, Bracket};
    // Widened, with its name.
    let outcome = edited(&before, "group bracket A-C\n");
    assert_eq!(
        groups(&outcome.document.score),
        [(Bracket, 0, 3, Some("Violins"))]
    );
    assert_eq!(
        notes(&outcome),
        ["hint lost: the bracket over A-B, which this one takes the place of"]
    );
    // Another symbol stands beside it, and one within nests.
    let outcome = edited(&before, "group brace A-B\n");
    assert_eq!(
        groups(&outcome.document.score),
        [(Bracket, 0, 2, Some("Violins")), (Brace, 0, 2, None)]
    );
    let wide = edited(&before, "group bracket A-C \"All\"\n").document;
    let outcome = edited(&wide, "group bracket B-C\n");
    assert_eq!(
        groups(&outcome.document.score),
        [(Bracket, 0, 3, Some("All")), (Bracket, 1, 3, None)]
    );
    // Two lines of one script both stand.
    let outcome = edited(&before, "group bracket A-C \"All\"\ngroup bracket A-B\n");
    assert_eq!(outcome.document.score.groups.len(), 2);

    let findings = refused(&before, "group bracket C-A\n");
    assert_eq!(findings[0].code, "part-unknown");
}

#[test]
fn a_group_left_with_one_part_goes() {
    font_or_skip!();
    let before = built("part A\npart B\npart C\ngroup bracket A-B\nbar 1\n");
    let outcome = edited(&before, "part B none\n");
    assert!(outcome.document.score.groups.is_empty());
    assert_eq!(
        notes(&outcome),
        ["hint lost: the bracket over A-B, which is left with one part"]
    );
    let outcome = edited(&before, "part C none\n");
    assert_eq!(outcome.document.score.groups.len(), 1);
}

#[test]
fn parts_without_ids_keep_their_names_while_others_go() {
    font_or_skip!();
    let mut before = built("part A\npart B\npart C\nbar 1\nA: C4/1\nB: D4/1\nC: E4/1\n");
    for part in &mut before.score.parts {
        part.source_id = String::new();
    }
    let outcome = edited(&before, "part P1 none\nbar 1\nP2: F4/1\n");
    let text = shown(&outcome.document);
    assert!(text.contains("P2: F4/1\nP3: E4/1\n"), "{text}");
}

#[test]
fn parts_and_bars_in_one_script() {
    font_or_skip!();
    let before = built(SONG);
    let outcome = edited(
        &before,
        "part Cl \"Clarinet\" sounds=-M2\npart Vc \"Cello\" clefs=bass\ngroup bracket Cl-Vc\n\
         copy 0-5 V to 0 Cl\ncopy 0-5 P.2 to 0 Vc\npart V none\npart P none\nbar 4\n\
         Vc: F2/2\n",
    );
    let score = &outcome.document.score;
    let names: Vec<&str> = score
        .parts
        .iter()
        .filter_map(|part| part.name.as_deref())
        .collect();
    assert_eq!(names, ["Clarinet", "Cello"]);
    let text = shown(&outcome.document);
    assert!(
        text.contains("bar 0 short key=1# time=3/4 tempo=\"Andante\" metronome=4:72\nCl: E4/4\n"),
        "{text}"
    );
    assert!(text.contains("Vc: F2/2\n"), "{text}");
    assert!(text.contains("sign@3=fine"), "{text}");
    assert!(
        notes(&outcome).contains(&"hint lost: P: the chord names that stood on it".to_string()),
        "{:?}",
        notes(&outcome)
    );
}

#[test]
fn what_a_part_line_cannot_do_is_refused() {
    font_or_skip!();
    let before = built("part P \"Piano\" clefs=treble,bass\npart F\nbar 1\n");
    let one = built("part P\nbar 1\n");
    for (document, script, code, said_of_it) in [
        (&one, "part P none\n", "refused", "one part at least"),
        (&one, "part X none\n", "part-unknown", "no part X"),
    ] {
        let findings = refused(document, script);
        assert_eq!(findings[0].code, code, "{}", said(&findings));
        assert_eq!(findings[0].line, Some(1), "{}", said(&findings));
        assert!(
            findings[0].message.contains(said_of_it),
            "{}",
            said(&findings)
        );
    }
    // Where it stands already is no move.
    assert_eq!(
        edited(&before, "part P before=F\n").document.to_file(),
        before.to_file()
    );
    // What comes after a part line stands under its own bar line.
    let findings = refused(&before, "bar 1\npart G\nG: C4/1\n");
    assert_eq!(findings[0].code, "bar-order", "{}", said(&findings));
}

#[test]
fn a_new_transposition_says_that_chord_names_follow() {
    font_or_skip!();
    let piece = |chords: &str| {
        built(&format!(
            "part Cl \"Clarinet\"\nbar 1 key=C\nCl: C4/1\n{chords}"
        ))
    };
    let said =
        |document: &Document| notes(&edited(document, "part Cl sounds=-M2\n"))[0].to_string();
    assert!(said(&piece("Cl chords: C@1\n")).ends_with(
        "Cl: its notes, key signatures and chord names are written anew for sounds=-M2, so that \
         it sounds as before: the chord names are now in its written pitch"
    ));
    assert!(said(&piece("")).ends_with(
        "Cl: its notes and key signatures are written anew for sounds=-M2, so that it sounds as \
         before"
    ));
}

#[test]
fn clefs_change_the_number_of_staves() {
    font_or_skip!();
    // One staff more rests, in a pickup as long as the rest of it.
    let before = built(SONG);
    let outcome = edited(&before, "part V clefs=treble,bass\n");
    let score = &outcome.document.score;
    assert_eq!(score.parts[0].staves.len(), 2);
    assert_eq!(score.parts.len(), 2);
    assert!(notes(&outcome).is_empty(), "{:?}", notes(&outcome));
    assert!(shown(&outcome.document).contains("part V \"Voice\" clefs=treble,bass"));

    // One fewer: what is on the lower staff goes into a part below it, and the
    // line's other items are the upper one's.
    let outcome = edited(&before, "part P clefs=treble sounds=-M2\n");
    let score = &outcome.document.score;
    assert_eq!(score.parts.len(), 3);
    assert_eq!(score.parts[1].staves.len(), 1);
    assert_eq!(score.parts[2].transpose, None);
    assert_eq!(score.parts[1].name.as_deref(), Some("Piano"));
    let text = shown(&outcome.document);
    assert!(text.contains("part P1 clefs=bass\n"), "{text}");
    assert!(text.contains("P1: G2/2.\n"), "{text}");
    assert!(
        notes(&outcome).contains(
            &"hint lost: P: its staff P.2, which is now a part of its own, P1".to_string()
        ),
        "{:?}",
        notes(&outcome)
    );

    // A lower staff of rests alone goes, and `before=` moves the upper one
    // only.
    let empty = built("part P clefs=treble,bass\npart F\nbar 1\nP.1: C5/1\n");
    let outcome = edited(&empty, "part P clefs=treble before=none\n");
    let score = &outcome.document.score;
    assert_eq!(score.parts.len(), 2);
    assert_eq!(score.parts[1].source_id, "P");
    assert_eq!(
        notes(&outcome),
        ["hint lost: P: its staff P.2, which held only rests"]
    );
    let parted = built("part P clefs=treble,bass\npart F\nbar 1\nP.1: C5/1\nP.2: C3/1\n");
    let outcome = edited(&parted, "part P clefs=treble before=none\n");
    let ids: Vec<&str> = outcome
        .document
        .score
        .parts
        .iter()
        .map(|part| part.source_id.as_str())
        .collect();
    assert_eq!(ids, ["P1", "F", "P"]);

    // A curve between the staves and a note drawn on the other one, which are
    // said to go.
    let mut crossed = built("part P clefs=treble,bass\nbar 1\nP.1: C5/2 C4!staff=2\nP.2: C3/1\n");
    let chord = |score: &Score, staff: usize| {
        score.parts[0].staves[staff].measures[0].voices[0].events[0].id()
    };
    let slur = Spanner::new(
        SpannerKind::Slur,
        chord(&crossed.score, 0),
        chord(&crossed.score, 1),
    );
    crossed.score.parts[0].spanners.push(slur);
    crossed.score.assign_ids();
    let outcome = edited(&crossed, "part P clefs=treble\n");
    assert!(
        outcome
            .document
            .score
            .parts
            .iter()
            .all(|part| part.spanners.is_empty())
    );
    assert_eq!(
        notes(&outcome)[1..],
        [
            "hint lost: P: the ties, slurs and other lines between the staves that parted",
            "hint lost: P: the drawing of its notes on a staff that parted from theirs",
        ]
    );

    // To drums and back while there are no notes, and not with them.
    let resting = built("part P\npart D\nbar 1\nP: C5/1\n");
    let outcome = edited(&resting, "part D clefs=percussion\n");
    assert!(shown(&outcome.document).contains("part D clefs=percussion\n"));
    let outcome = edited(&outcome.document, "part D clefs=bass\n");
    assert!(shown(&outcome.document).contains("part D clefs=bass\n"));
    let findings = refused(&resting, "part P clefs=percussion\n");
    assert!(findings[0].message.contains("percussion"));
}

/// The clefs, transposition, instrument, name and short name of a part.
type Dressed<'a> = (
    Vec<Clef>,
    Option<Transpose>,
    Option<Instrument>,
    Option<&'a str>,
    Option<&'a str>,
);

fn dressed(score: &Score, part: usize) -> Dressed<'_> {
    let part = &score.parts[part];
    let clefs = part
        .staves
        .iter()
        .map(|staff| staff.measures[0].attributes.clef.unwrap_or(Clef::TREBLE))
        .collect();
    (
        clefs,
        part.transpose,
        part.instrument,
        part.name.as_deref(),
        part.abbreviation.as_deref(),
    )
}

#[test]
fn instrument_item_fills_what_the_line_leaves_out() {
    font_or_skip!();
    let clarinet = Instrument::ClarinetBFlat;
    let b_flat = clarinet.row().transpose;
    // In a new score, and in one that exists.
    let new = built("part C instrument=\"Clarinet in Bb\"\nbar 1\n");
    let added = edited(
        &built("part P\nbar 1\n"),
        "part C instrument=ClarinetInBb\n",
    )
    .document;
    for (score, at) in [(&new.score, 0), (&added.score, 1)] {
        assert_eq!(
            dressed(score, at),
            (
                vec![Clef::TREBLE],
                b_flat,
                Some(clarinet),
                Some("Clarinet in B♭"),
                Some("Cl.")
            )
        );
    }

    // What the line says wins, also where it says nothing is there.
    let said = built(
        "part P \"Melody\" clefs=bass short=\"\" sounds=+P1 instrument=\"clarinet in B♭\"\n\
         part H instrument=horn short=\"Cor\"\nbar 1\n",
    );
    assert_eq!(
        dressed(&said.score, 0),
        (vec![Clef::BASS], None, Some(clarinet), Some("Melody"), None)
    );
    assert_eq!(dressed(&said.score, 1).3, Some("Horn in F"));
    assert_eq!(dressed(&said.score, 1).4, Some("Cor"));
    let piano = edited(&said, "part K instrument=Piano before=P\n").document;
    assert_eq!(dressed(&piano.score, 0).0, [Clef::TREBLE, Clef::BASS]);

    // The names follow the language of those the score has.
    let japanese = built("part F \"フルート\"\npart C instrument=Cello\nbar 1\n");
    assert_eq!(dressed(&japanese.score, 1).3, Some("チェロ"));
    let added = edited(&japanese, "part V instrument=Violin\n").document;
    assert_eq!(dressed(&added.score, 2).3, Some("ヴァイオリン"));
}

#[test]
fn instrument_item_changes_a_part() {
    font_or_skip!();
    let flute = built("part F instrument=Flute\nbar 1\nF: C5/2 G5\n");

    // Down into the range of a tuba, under its name and clef.
    let outcome = edited(&flute, "part F instrument=Tuba\n");
    let score = &outcome.document.score;
    assert_eq!(
        dressed(score, 0),
        (
            vec![Clef::BASS],
            None,
            Some(Instrument::Tuba),
            Some("Tuba"),
            Some("Tba.")
        )
    );
    assert!(shown(&outcome.document).contains("F: C3/2 G3\n"));
    assert_eq!(
        notes(&outcome),
        ["hint respelled: F: its notes are moved 2 octaves down, into the range of Tuba"]
    );

    // A transposing one sounds the same, written anew.
    let outcome = edited(&flute, "part F instrument=\"Clarinet in Bb\"\n");
    assert!(
        shown(&outcome.document).contains("F: D5/2 A5\n"),
        "{}",
        shown(&outcome.document)
    );
    assert_eq!(
        notes(&outcome),
        [
            "hint respelled: F: its notes and key signatures are written anew for sounds=-M2, so \
          that it sounds as before"
        ]
    );

    // What else the line says wins, and then nothing is said to be written anew.
    let line = "part F \"Solo\" clefs=alto short=\"S.\" sounds=+P1 instrument=\"Clarinet in Bb\"\n";
    let outcome = edited(&flute, line);
    assert_eq!(
        dressed(&outcome.document.score, 0),
        (
            vec![Clef::ALTO],
            None,
            Some(Instrument::ClarinetBFlat),
            Some("Solo"),
            Some("S.")
        )
    );
    assert!(shown(&outcome.document).contains("F: C5/2 G5\n"));
    assert!(notes(&outcome).is_empty(), "{:?}", notes(&outcome));

    // The instrument it has already is no change.
    let same = edited(&outcome.document, line);
    assert_eq!(same.document.to_file(), outcome.document.to_file());

    // A piano's lower staff becomes a part of its own, and an empty one goes.
    let piano = built("part P instrument=Piano\nbar 1\nP.1: C5/1\nP.2: C3/1\n");
    let outcome = edited(&piano, "part P instrument=Flute\n");
    assert_eq!(outcome.document.score.parts.len(), 2);
    assert_eq!(
        notes(&outcome),
        ["hint lost: P: its staff P.2, which is now a part of its own, P1"]
    );
    let findings = refused(&piano, "part P clefs=treble,bass instrument=Flute\n");
    assert_eq!(findings[0].code, "bad-item");
    assert_eq!(
        findings[0].message,
        "Flute has 1 staff and clefs= names 2: leave clefs= out"
    );
    let findings = refused(&piano, "part P instrument=\"Drum Set\"\n");
    assert!(findings[0].message.contains("percussion"));

    // The sound chosen for it was for what it played; the volume stays.
    let mut chosen = flute.clone();
    let id = chosen.score.parts[0].id;
    chosen.sounds = vec![Sound {
        program: Some(40),
        gain_db: -3.0,
        ..Sound::new(id)
    }];
    let outcome = edited(&chosen, "part F instrument=Oboe\n");
    assert_eq!(outcome.document.sounds[0].program, None);
    assert_eq!(outcome.document.sounds[0].gain_db, -3.0);
    assert_eq!(notes(&outcome), ["hint lost: F: the sound chosen for it"]);
    // A rename and a change that leaves it what it played keep it.
    for script in ["part F \"Melody\"\n", "part F instrument=Flute\n"] {
        let outcome = edited(&chosen, script);
        assert_eq!(outcome.document.sounds, chosen.sounds, "{script}");
    }

    // A part that plays it already keeps its number, and the clefs it changes
    // to; the instrument is only written down.
    let second =
        built("part V \"Violin II\" short=\"Vn. II\"\nbar 1\nV: C5/1\nbar 2\nV: clef=alto C4/1\n");
    let outcome = edited(&second, "part V instrument=Violin\n");
    let part = &outcome.document.score.parts[0];
    assert_eq!(part.instrument, Some(Instrument::Violin));
    assert_eq!(shown(&outcome.document), shown(&second));
    assert!(notes(&outcome).is_empty(), "{:?}", notes(&outcome));

    // A change to an instrument of another clef takes the later clefs, and
    // says so.
    let cello = built("part C instrument=Cello\nbar 1\nC: C3/1\nbar 2\nC: clef=tenor C4/1\n");
    let outcome = edited(&cello, "part C instrument=Viola\n");
    assert!(!shown(&outcome.document).contains("clef=tenor"));
    assert_eq!(
        notes(&outcome),
        ["hint lost: bar 2 C: a clef change of the bar"]
    );

    // A name that reads as an instrument is left to say it; under any other the
    // part keeps the one it had.
    let named = built("part F \"Flute\"\nbar 1\nF: C5/1\n");
    let melody = edited(&named, "part F \"Melody\"\n").document;
    assert_eq!(melody.score.parts[0].instrument, Some(Instrument::Flute));
    let oboe = edited(&melody, "part F \"Oboe\"\n").document;
    assert_eq!(oboe.score.parts[0].instrument, None);
    assert_eq!(oboe.score.instrument_of(0), Some(Instrument::Oboe));
    // So does the line `show` wrote, where the name alone is changed in it.
    let line = "part F \"Bells\" clefs=treble short=\"\" instrument=\"Flute\"\n";
    let bells = edited(&melody, line).document;
    assert_eq!(bells.score.parts[0].instrument, Some(Instrument::Flute));
}

#[test]
fn a_new_name_takes_the_language_of_its_instruments_names_first() {
    if font().is_none() {
        eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
        return;
    }
    // The names share no language, the cello's own is Italian.
    let held = "part E \"English Horn\" instrument=\"English Horn\"\n\
                part V \"Violoncello\" instrument=Cello\n\
                bar 1\nE: C5/1\nV: C3/1\n";
    let added = edited(&built(held), "part W instrument=Cello\n");
    let name = |score: &Score, at: usize| score.parts[at].name.clone();
    assert_eq!(
        name(&added.document.score, 2).as_deref(),
        Some("Violoncello")
    );
    let written = held.replace("bar 1", "part W instrument=Cello\nbar 1");
    assert_eq!(
        name(&built(&written).score, 2).as_deref(),
        Some("Violoncello")
    );
}
