//! What a script with a slip in it is told.

use otofu_model::Score;
use otofu_text::form::ARTICULATIONS;
use otofu_text::from_text;

fn built(text: &str) -> Score {
    from_text(text).unwrap_or_else(|findings| panic!("{findings:#?}\n{text}"))
}

fn said(text: &str) -> Vec<String> {
    let findings = from_text(text).expect_err(text);
    findings.iter().map(ToString::to_string).collect()
}

#[test]
fn a_tempo_of_a_number_alone_is_refused() {
    for (written, rate) in [("120", "120"), ("4=96", "96")] {
        let said = said(&format!("part P1\nbar 1 tempo={written}\nP1: C4/1\n"));
        assert_eq!(
            said,
            [format!(
                "error bad-item: bar 1 (line 2): tempo= is words, as tempo=\"Allegro\"; \
                 {rate} a minute is metronome=4:{rate}"
            )]
        );
    }
    // Words in quotes are what was meant, whatever they are.
    built("part P1\nbar 1 tempo=\"120\"\nP1: C4/1\n");
    built("part P1\nbar 1 tempo=Andante\nP1: C4/1\n");
}

#[test]
fn curly_quotes_are_refused_where_a_string_opens() {
    for (script, right) in [
        ("bar 1 tempo=“Con moto”\nP1: C4/1\n", "tempo=\"Con moto\""),
        ("bar 1 rehearsal=“A”\nP1: C4/1\n", "rehearsal=\"A\""),
        (
            "bar 1\nP1: C4/1!text“molto dolce”\n",
            "!text\"molto dolce\"",
        ),
        ("title “Rain”\nbar 1\nP1: C4/1\n", "title \"Rain\""),
        (
            "part Vc “Solo Cello” clefs=bass\nbar 1\nP1: C4/1\n",
            "part Vc \"Solo Cello\"",
        ),
        ("part Vc short=“Vc.”\nbar 1\nP1: C4/1\n", "short=\"Vc.\""),
        (
            "part Q\ngroup bracket P1-Q “Both”\nbar 1\nP1: C4/1\n",
            "\"Both\"",
        ),
    ] {
        let said = said(&format!("part P1\n{script}"));
        assert_eq!(said.len(), 1, "{script}{said:?}");
        assert!(
            said[0].contains("curly quotes") && said[0].ends_with(right),
            "{said:?}"
        );
    }
    // Within straight quotes, and in lyrics, they are letters like any other.
    built("title \"The “Rain”\"\npart P1\nbar 1\nP1: C4/1\nP1 lyrics: “Oh”\n");
}

#[test]
fn a_part_named_none_in_quotes_is_not_taken_for_none() {
    assert_eq!(
        said("part P1 \"none\"\nbar 1\nP1: C4/1\n"),
        ["error bad-item: line 1: to take a part out, write part P1 none, without quotes"]
    );
    // `show` writes the clefs after a name, so its own line is still read.
    built("part P1 \"none\" clefs=treble\nbar 1\nP1: C4/1\n");
}

/// That `script`, after a part line, has this one thing wrong with it.
fn says(script: &str, message: &str) {
    let said = said(&format!("part P1\n{script}\n"));
    assert_eq!(said.len(), 1, "{script}\n{said:#?}");
    assert!(said[0].ends_with(message), "{script}\n{}", said[0]);
}

fn note(line: &str, message: &str) {
    says(&format!("bar 1\nP1: {line}"), message);
}

#[test]
fn a_misspelt_note_is_shown_as_it_is_written() {
    for (written, right) in [
        ("Fis4/1", "a sharp is written #: F#4"),
        ("Fs4/1", "a sharp is written #: F#4"),
        ("F♯4/1", "a sharp is written #: F#4"),
        ("Bes4/1", "a flat is written b: Bb4"),
        ("B♭4/1", "a flat is written b: Bb4"),
        ("Cn4/1", "a natural is the letter alone: C4"),
        ("H4/1", "there is no H, B is meant: B4"),
        ("Es4/1", "a sharp is written # and a flat b: E#4 or Eb4"),
    ] {
        let name = written.strip_suffix("/1").unwrap();
        note(written, &format!("\"{name}\" is not a note; {right}"));
    }
    note("F4#/1", "a sharp goes before the octave: F#4");
    note("B4b/1", "a flat goes before the octave: Bb4");
    note("[A3b C4]/1", "a flat goes before the octave: Ab3");
    note("R/1", "a rest is r: r/4");
    note("z/1", "a rest is r: r/4");
}

#[test]
fn a_misspelt_value_or_separator_is_named() {
    note(
        "C4q",
        "a value is a number after a slash: C4/4 is a quarter, C4/8 an eighth",
    );
    note("C4:4", "a value follows a slash, not a colon: C4/4");
    note(
        "C4 /1",
        "\"/1\": a value is written against its note, with no space: C4/4",
    );
    note(
        "C4/1\\f",
        "there are no backslashes; a mark starts with !, so this is !f",
    );
    note("C4/2, D4", "no commas: a space alone separates notes");
    note("[C4, E4]/1", "no commas: a space alone separates notes");
    note(
        "C4/1!p.",
        "a dot follows the value, before the marks: C4/4.!p",
    );
    note(
        "C4 E4]/1",
        "] closes no chord: a chord opens with [, as [C4 E4]/2",
    );
    note(
        "3{C4/8 D4 E4}/4 r/2 r/4",
        "the values stand on the notes within the braces, with none after them: 3{C4/8 D4 E4}",
    );
    note(
        "(3 C4/8 D4 E4",
        "\"(3\": a triplet is written 3{C4/8 D4 E4}",
    );
    note(
        "grace D5/8 C5/1",
        "grace notes stand within braces: grace{D5/8} C5/4",
    );
}

#[test]
fn a_bracket_or_a_brace_is_one_mistake() {
    note(
        "[E3 G3 Cn4]/2 [E3 G3 C4]",
        "\"Cn4\" is not a note; a natural is the letter alone: C4",
    );
    note("[C4/1 E4]", "the value goes after the bracket: [C4 E4]/2");
    note("[C4 E4/1", "a [ is never closed with ]: [C4 E4]/2");
    note("[C4 E4 [G4 B4]/1", "a [ is never closed with ]: [C4 E4]/2");
    note("grace{D5/8 C5/1", "a { is never closed with }");
}

#[test]
fn a_misspelt_mark_is_named() {
    for name in ["trill", "accent"] {
        note(
            &format!("C4/1!{name}=3"),
            &format!("!{name} takes no value"),
        );
    }
    note(
        "C4/1!staccato-end",
        "!staccato has no -end; only hairpins, pedals and octave lines do",
    );
    for (mark, value) in [("finger", "1"), ("tremolo", "3"), ("staff", "2")] {
        note(
            &format!("C4/1!{mark}"),
            &format!("!{mark} takes a value: !{mark}={value}"),
        );
    }
    note(
        "C4/1!forte",
        "a dynamic is written !f; they are !ppp !pp !p !mp !mf !f !ff !fff !sfz !sf !fp !rfz !fz",
    );
    note(
        "C4/1!slur(",
        "a slur is ( after its first note and ) after its last: C4/4( D4)",
    );
}

#[test]
fn a_bar_line_spelt_otherwise_is_the_only_error() {
    for (written, message) in [
        ("Bar 2", "a bar line is written: bar 2"),
        ("measure 2", "a bar line is written: bar 2"),
        ("Bar 2:", "a bar line is written: bar 2"),
        ("bar 2:", "a bar line takes no colon: bar 2"),
    ] {
        says(
            &format!("bar 1\nP1: C4/1\n{written}\nP1: D4/1\nbar 3\nP1: E4/1"),
            message,
        );
    }
}

#[test]
fn a_missing_or_repeated_bar_line_is_the_only_error() {
    let missing = "is the line `bar 2` missing above this one? A second voice is P1v2";
    says(
        "bar 1\nP1: C4/1~\nP1: C4/1\nbar 3\nP1: E4/1",
        &format!("bar 1 P1 (line 4): bar 1 already has a P1 line (line 3): {missing}"),
    );
    says(
        "bar 1\nP1: C4/1\nP1: D4/1",
        &format!("bar 1 P1 (line 4): bar 1 already has a P1 line (line 3): {missing}"),
    );
    for after in ["\nbar 3\nP1: E4/1", "\nbar 2\nP1: E4/1", ""] {
        says(
            &format!("bar 1\nP1: C4/1\nbar 1\nP1: D4/1{after}"),
            "bar 1 (line 4): bar 1 has its bar line on line 2 already, with other notes under it: \
             should this be bar 2?",
        );
    }
    says(
        "bar 1\nP1: C4/1\nP1: C4/1\nbar 2\nP1: E4/1",
        "bar 1 already has this line (line 3): is a bar line missing above this one? If not, it \
         is sent twice, or is a second voice (v2), the lower staff of a piano (P1.2) or a second \
         verse (lyrics2)",
    );
}

#[test]
fn a_quote_with_no_partner_is_the_only_error() {
    let message = "a quote opened on this line is never closed; a string stands between two, as \
                   \"Piano\", and a quote inside one is written twice";
    for script in [
        "composer \"A\npart P1 \"Flute\"\nbar 1\nP1: C4/1",
        "part P1 \"Flute clefs=treble,bass\nbar 1\nP1.1: C4/1\nP1.2: C3/1",
        "part P1 Flute\" short=\"Fl.\"\nbar 1\nP1: C4/1",
        "part P1\nbar 1 tempo=Lento\"\nP1: C4/1\nbar 2\nP1: C4/1",
        "part P1\nbar 1\nP1: C4/1!tech\"pizz.\nbar 2\nP1: C4/1",
    ] {
        let said = said(script);
        assert_eq!(said.len(), 1, "{script}\n{said:#?}");
        assert!(said[0].ends_with(message), "{script}\n{}", said[0]);
    }
}

#[test]
fn a_word_that_is_no_verb_names_the_verbs() {
    let verbs = "the verbs are insert, delete, copy, rebar and transpose";
    for (written, instead) in [
        (
            "add 2 after 1",
            "insert 2 after 4 puts in empty bars, part P2 \"Cello\" a part",
        ),
        (
            "remove 1",
            "delete 9-10 takes bars out, part P1 none a part",
        ),
        ("move 1 to 3", "copy 1-4 to 9, then delete 1-4"),
        (
            "duplicate 1-2 to 3",
            "copy 1-4 to 9 writes bars 1 to 4 again from bar 9",
        ),
    ] {
        let word = written.split(' ').next().unwrap();
        says(
            &format!("bar 1\nP1: C4/1\n{written}"),
            &format!("there is no {word}: {instead}; {verbs}"),
        );
    }
}

#[test]
fn a_wrong_verb_says_what_is_wrong_with_it() {
    for (written, message) in [
        ("transpose all −M2", "write the minus as a plain -: -M2"),
        (
            "transpose all -M4",
            "there is no M4: fourths, fifths and octaves are P, as -P4, the others M or m",
        ),
        (
            "transpose all -P2",
            "there is no P2: fourths, fifths and octaves are P, the others M or m, as -M2",
        ),
        ("transpose all M2", "an interval says which way: -M2 or +M2"),
        ("transpose all -M2 with key", "with-key is one word"),
        (
            "transpose P1 all -M2",
            "the bars or all come first: transpose all P1 -M2",
        ),
        (
            "delete P1",
            "write delete 9, or delete 9-10; a part is taken out by part P1 none",
        ),
    ] {
        says(&format!("bar 1\nP1: C4/1\n{written}"), message);
    }
}

#[test]
fn a_wrong_part_line_says_what_is_wrong_with_it() {
    for word in ["remove", "-"] {
        says(
            &format!("part P2 {word}\nbar 1\nP1: C4/1"),
            &format!(
                "a part line takes a name in quotes, clefs=, short=, sounds=, instrument= and \
                 before=, or none alone, which takes the part out; not \"{word}\""
            ),
        );
    }
    for (written, message) in [
        ("part P2: \"Flute\"", "a part line takes no colon: part P2"),
        (
            "part P2 Clarinet in Bb clefs=treble",
            "write the name in quotes: part P2 \"Clarinet in Bb\"",
        ),
        (
            "part P2 clef=bass",
            "a part line takes clefs=, with an s: clefs=bass",
        ),
        (
            "part P2 clefs=treble bass",
            "clefs= takes one clef a staff, with commas and no spaces: clefs=treble,bass",
        ),
        ("part P2 clefs = bass", "no spaces around =: clefs=bass"),
    ] {
        says(&format!("{written}\nbar 1\nP1: C4/1"), message);
    }
}

#[test]
fn a_wrong_line_says_what_is_wrong_with_it() {
    for (written, message) in [
        ("bar 1 key = G", "no spaces around =: key=G"),
        ("bar 1 key= G", "no spaces around =: key=G"),
        (
            "bar 1 tempo = \"Lento\"",
            "no spaces around =: tempo=\"Lento\"",
        ),
        (
            "bar 1 key=G major",
            "key= takes one word: key=G is G major, key=Em is E minor",
        ),
        (
            "bar 1 key=Gmaj",
            "key= is a name, as G for G major or Em for E minor, or a count, as 2# or 3b, not \
             \"Gmaj\"",
        ),
        ("bar 1 # the start", "a comment starts with %: % the start"),
    ] {
        says(&format!("{written}\nP1: C4/1"), message);
    }
    for comment in ["# the start", "// the start"] {
        says(
            &format!("bar 1\n{comment}\nP1: C4/1"),
            "a comment starts with %: % the start",
        );
    }
    says(
        "bar 1\nP1: C4/1\nlyrics: la la",
        "a line of words starts with its staff, as P1 lyrics: la la",
    );
    says(
        "bar 1\nP1: C4/1\nchords: C@1",
        "a line of chord names starts with its staff, as P1 chords: C@1",
    );
    says(
        "bar 1\nP1: C4/1\nP1 lyrics 2: la",
        "a verse number stands against lyrics: P1 lyrics2:",
    );
}

#[test]
fn a_part_with_two_staves_asks_which() {
    let score = built("part P1 clefs=treble,bass\nbar 1\nP1.1: C4/1\n");
    let finding = otofu_text::place::staff(&score, "P1").expect_err("two staves");
    assert_eq!(finding.message, "P1 has 2 staves; name one: P1.1 or P1.2");
}

#[test]
fn a_missing_bar_line_names_what_the_line_could_be() {
    let missing = "is the line `bar 2` missing above this one?";
    // A line of words twice is no sign of a bar line that is missing.
    says(
        "bar 1\nP1: C4/1\nP1 lyrics: a\nP1 lyrics: b",
        "bar 1 already has this line (line 4): is a bar line missing above this one? If not, it \
         is sent twice, or is a second voice (v2), the lower staff of a piano (P1.2) or a second \
         verse (lyrics2)",
    );
    says(
        "bar 1\nP1: C4/1\nP1 chords: C@1\nP1 chords: G@1",
        &format!(
            "(line 5): bar 1 already has a P1 chords line (line 4): {missing} A bar's chord names \
             go on one line"
        ),
    );
}

#[test]
fn a_rarer_slip_is_named() {
    note(
        "Fisis4/1",
        "\"Fisis4\" is not a note; a double sharp is written ##: F##4",
    );
    note(
        "Beses4/1",
        "\"Beses4\" is not a note; a double flat is written bb: Bbb4",
    );
    note(
        "C4/1 #x",
        "\"#x\": a comment starts with %, and a sharp follows its letter: F#4",
    );
    note("C4/1!tie", "a tie is ~ right after its note: C4/2~");
    note("C4/1!triplet", "a triplet is written 3{C4/8 D4 E4}");
    note(
        "C4/1!wobble",
        "there is no mark !wobble; marks are dynamics as !f, !staccato !accent !fermata !trill and \
         others, !cresc ... !cresc-end, and words as !text\"...\" or !tech\"...\"",
    );
}

#[test]
fn instrument_item_unknown_names_the_choices() {
    for (written, near) in [
        ("instrument=Flut", "\"Flute\", \"Alto Flute\""),
        (
            "instrument=Clarinet",
            "\"Clarinet in Bb\", \"Clarinet in Eb\", \"Clarinet in A\", \"Bass Clarinet\"",
        ),
        ("instrument=\"Alto Sax\"", "\"Alto Saxophone\""),
        ("instrument=Violon", "\"Violin\""),
        ("instrument=Trumpet", "\"Trumpet in Bb\", \"Trumpet in C\""),
    ] {
        let said = said(&format!("part P {written}\nbar 1\n"));
        let value = written.trim_start_matches("instrument=").trim_matches('"');
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with(&format!(
                "error bad-item: line 1: there is no instrument \"{value}\"; the nearest: {near}"
            )) && said[0].ends_with("; `otofu instruments` lists them all"),
            "{said:?}"
        );
    }
    // Words that belong to the name are one fault, with what to write.
    for name in ["Alto Saxophone", "Clarinet in Bb"] {
        let said = said(&format!("part P instrument={name}\nbar 1\n"));
        assert_eq!(
            said,
            [format!(
                "error bad-item: line 1: write the instrument in quotes: instrument=\"{name}\""
            )]
        );
    }
}

#[test]
fn switch_line_on_the_first_bar_is_refused() {
    for (line, instrument) in [
        ("P1 instrument: \"Piccolo\"", "Piccolo"),
        ("P1 instrument: -", "Oboe"),
    ] {
        let said = said(&format!("part P1\nbar 1\n{line}\nP1: C4/1\n"));
        assert_eq!(
            said,
            [format!(
                "error bad-item: line 3: the first bar takes no instrument line: what plays from \
                 the start is the part's own, so write part P1 instrument=\"{instrument}\""
            )]
        );
    }
    // A pickup is the first bar, whatever its number.
    let said = said("part P1\nbar 0 short\nP1 instrument: \"Oboe\"\nP1: C4/4\n");
    assert!(
        said[0].contains("the first bar takes no instrument line"),
        "{said:?}"
    );
}

#[test]
fn switch_line_mistakes_are_told() {
    let head = "part P1\npart D clefs=percussion\npart K clefs=treble,bass\nbar 1\nbar 2\n";
    for (line, message) in [
        (
            "P1 instrument: \"Alto Sax\"",
            "there is no instrument \"Alto Sax\"; the nearest: \"Alto Saxophone\"",
        ),
        (
            "P1 instrument: \"Treble staff\"",
            "\"Treble staff\" is a choice of a staff, not an instrument to change to",
        ),
        (
            "P1 instrument: \"Drum Set\"\nP1: C5/1",
            "is a pitch on a percussion staff",
        ),
        (
            "D instrument: \"Oboe\"\nD: sn/1",
            "is a drum, which stands only on a staff with clefs=percussion",
        ),
        (
            "K.2 instrument: \"Cello\"",
            "an instrument is the whole part's: write K instrument:",
        ),
        (
            "Q instrument: \"Oboe\"",
            "there is no part Q; the parts are: P1, D, K",
        ),
        (
            "P1 instrument: Alto Flute sounds=-P4",
            "write the instrument in quotes: P1 instrument: \"Alto Flute\"",
        ),
        (
            "P1 instrument: short=\"Ob.\"",
            "name the instrument, P1 instrument: \"Oboe\", say its sounds=, or write - to take a \
             change off",
        ),
        (
            "P1 instrument: \"Oboe\" short=Ob.",
            "short=\"\" prints none, and short=own the part's own",
        ),
        (
            "P1 instrument: \"Oboe\" sounds=up",
            "or +P1 for concert pitch",
        ),
        (
            "P1 instrument: \"Oboe\" clefs=treble",
            "an instrument line takes a name in quotes, sounds= and short=; not \"clefs\"",
        ),
        (
            "instrument: \"Oboe\"",
            "a line of an instrument starts with its part, as P1 instrument: \"Oboe\"",
        ),
        (
            "P1 instrument: \"Oboe\"\nP1 instrument: \"Flute\"",
            "bar 2 already has a P1 instrument line (line 6)",
        ),
    ] {
        let said = said(&format!("{head}{line}\n"));
        assert!(
            said.iter().any(|said| said.contains(message)),
            "{line}\n{said:#?}"
        );
        assert!(said[0].contains("line "), "{said:?}");
    }
}

#[test]
fn quarter_token_spelt_otherwise_is_put_right() {
    let line = |note: &str| said(&format!("part P1\nbar 1\nP1: {note}/1\n")).remove(0);
    for (written, right) in [
        ("Cqs4", "a quarter sharp is written q#: Cq#4"),
        ("cih4", "a quarter sharp is written q#: Cq#4"),
        ("C+4", "a quarter sharp is written q#: Cq#4"),
        ("Cqf4", "a quarter flat is written qb: Cqb4"),
        ("Ceh4", "a quarter flat is written qb: Cqb4"),
        ("Ctqs4", "three quarters sharp is written tq#: Ctq#4"),
        ("Cisih4", "three quarters sharp is written tq#: Ctq#4"),
        ("Ctqf4", "three quarters flat is written tqb: Ctqb4"),
        ("Ceseh4", "three quarters flat is written tqb: Ctqb4"),
        ("Cn4", "a natural is the letter alone: C4"),
        ("Cn^", "\"Cn^\" needs an octave: Cn^4"),
        ("C4q#", "a quarter tone's sign goes before the octave: Cq#4"),
        (
            "C4tqb",
            "a quarter tone's sign goes before the octave: Ctqb4",
        ),
        ("C4#^", "a quarter tone's sign goes before the octave: C#^4"),
        ("C4bv", "a quarter tone's sign goes before the octave: Cbv4"),
    ] {
        let said = line(written);
        assert!(said.ends_with(right), "{written}: {said}");
    }

    // A message names a note by the token the script wrote.
    let said = said("part P1\nbar 1\nP1: Cn^4/2~ Dbv4\n");
    assert!(
        said[0].contains("Cn^4~ is followed by Dbv4; a tie holds one pitch: write Cn^4"),
        "{said:?}"
    );
}

#[test]
fn playing_marks_refuse_an_end_and_a_value() {
    for (name, _) in ARTICULATIONS {
        note(
            &format!("C4/1!{name}-end"),
            &format!("!{name} has no -end; only hairpins, pedals and octave lines do"),
        );
        note(
            &format!("C4/1!{name}=3"),
            &format!("!{name} takes no value"),
        );
    }
    // A rest and a grace note hold none.
    note(
        "r/1!harmonic",
        "a rest takes no tie, slur, articulation, ornament, finger or staff",
    );
    note(
        "grace{D5/8!stopped} C5/1",
        "a grace note takes ~ ( ) and !staff= alone",
    );
}

#[test]
fn playing_marks_under_another_name_are_answered_with_their_own() {
    for (written, name) in [
        ("spicc", "spiccato"),
        ("softaccent", "soft-accent"),
        ("harm", "harmonic"),
        ("harmonics", "harmonic"),
        ("flageolet", "harmonic"),
        ("openstring", "open-string"),
        ("thumb", "thumb-position"),
        ("snap", "snap-pizzicato"),
        ("snap-pizz", "snap-pizzicato"),
        ("bartok", "snap-pizzicato"),
        ("fingernail", "fingernails"),
        ("nail", "fingernails"),
        ("plus", "stopped"),
        ("half-stopped", "half-muted"),
        ("half-open", "half-muted"),
    ] {
        note(&format!("C4/1!{written}"), &format!("the mark is !{name}"));
    }
}
