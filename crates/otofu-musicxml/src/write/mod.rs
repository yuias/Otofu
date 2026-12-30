//! Writes a [`Score`] as a MusicXML 4.0 `score-partwise` document.
//!
//! The schema fixes the order of an element's children, and the reader gives
//! some positions a meaning the schema does not (a clef is a clef change only
//! past the start of a bar). So the order below is the one both accept, and
//! each area of the format sits in its own module.

mod direction;
mod layout;
mod notations;
mod note;

use std::collections::{BTreeSet, HashSet};
use std::io::{Cursor, Write};

use otofu_format::SourceLayout;
use otofu_model::{
    Accidental, BarStyle, Barline, Beats, Break, Clef, ClefShape, EndingStop, Event, GroupSymbol,
    InstrumentSwitch, Key, Measure, MeasureAttributes, NameLanguage, NotePlacement, Part,
    PartGroup, Score, ScoreInfo, Staff, TimeSignature, TimeSymbol, Transpose, Voice,
};
use quick_xml::Writer;
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event as XmlEvent};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::spanner::Place;
use notations::Spans;
use note::Slot;

/// What an export names as the program that wrote it.
pub(crate) const SOFTWARE: &str = "Otofu";

/// A quick-xml writer over a `Vec`, which cannot fail to write.
struct Xml(Writer<Vec<u8>>);

const SINK: &str = "writing to a Vec cannot fail";

impl Xml {
    fn new() -> Self {
        Self(Writer::new_with_indent(Vec::new(), b' ', 2))
    }

    fn declaration(&mut self) {
        self.0
            .write_event(XmlEvent::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
            .expect(SINK);
    }

    fn open(&mut self, name: &str, attributes: &[(&str, &str)]) {
        let start = BytesStart::new(name).with_attributes(attributes.iter().copied());
        self.0.write_event(XmlEvent::Start(start)).expect(SINK);
    }

    fn close(&mut self, name: &str) {
        self.0
            .write_event(XmlEvent::End(BytesEnd::new(name)))
            .expect(SINK);
    }

    fn empty(&mut self, name: &str, attributes: &[(&str, &str)]) {
        let start = BytesStart::new(name).with_attributes(attributes.iter().copied());
        self.0.write_event(XmlEvent::Empty(start)).expect(SINK);
    }

    /// An element holding only text; an empty text is written as an empty
    /// element, which the reader takes as absent.
    fn text(&mut self, name: &str, attributes: &[(&str, &str)], text: &str) {
        if text.is_empty() {
            return self.empty(name, attributes);
        }
        self.0
            .create_element(name)
            .with_attributes(attributes.iter().copied())
            .write_text_content(BytesText::new(text))
            .expect(SINK);
    }

    fn finish(self) -> String {
        let mut document = String::from_utf8(self.0.into_inner()).expect("quick-xml writes UTF-8");
        document.push('\n');
        document
    }
}

/// The score in a compressed `.mxl` container.
///
/// The container's rules are the MusicXML 4.0 specification's: `mimetype` first,
/// stored, with no extra field, then the container description and the score.
/// `zip` is built without its `time` feature, so every entry is stamped
/// 1980-01-01 and the same score gives the same bytes.
pub(crate) fn mxl(score: &Score, layout: &SourceLayout) -> Vec<u8> {
    const SCORE_ENTRY: &str = "score.musicxml";
    let container = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container><rootfiles><rootfile \
         full-path=\"{SCORE_ENTRY}\" media-type=\"application/vnd.recordare.musicxml+xml\"/>\
         </rootfiles></container>\n"
    );
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, options, contents) in [
        ("mimetype", stored, "application/vnd.recordare.musicxml"),
        ("META-INF/container.xml", deflated, container.as_str()),
        (SCORE_ENTRY, deflated, self::score(score, layout).as_str()),
    ] {
        archive.start_file(name, options).expect(SINK);
        archive.write_all(contents.as_bytes()).expect(SINK);
    }
    archive.finish().expect(SINK).into_inner()
}

pub(crate) fn score(score: &Score, layout: &SourceLayout) -> String {
    // Every field is named, with no `..`, so that a field added to the model
    // fails to compile here until it is written or skipped on purpose.
    let Score {
        next_id: _,
        info,
        parts,
        groups,
    } = score;
    let ids = part_ids(parts);

    let mut xml = Xml::new();
    xml.declaration();
    xml.open("score-partwise", &[("version", "4.0")]);
    let ScoreInfo {
        id: _,
        title,
        subtitle,
        composer,
        arranger,
        lyricist,
        copyright,
    } = info;
    if let Some(title) = title {
        xml.open("work", &[]);
        xml.text("work-title", &[], title);
        xml.close("work");
        // The reader takes a lone `<movement-title>` for the title, and one
        // beside a `<work-title>` for the subtitle, so a subtitle with no title
        // is left to its credit.
        if let Some(subtitle) = subtitle {
            xml.text("movement-title", &[], subtitle);
        }
    }
    xml.open("identification", &[]);
    for (kind, name) in [
        ("composer", composer),
        ("arranger", arranger),
        ("lyricist", lyricist),
    ] {
        if let Some(name) = name {
            xml.text("creator", &[("type", kind)], name);
        }
    }
    if let Some(rights) = copyright {
        xml.text("rights", &[], rights);
    }
    xml.open("encoding", &[]);
    xml.text("software", &[], SOFTWARE);
    // `Note::accidental` is the printed accidental for every note; beams and
    // stems may be left to the engraver, so they are not claimed.
    xml.empty("supports", &[("element", "accidental"), ("type", "yes")]);
    xml.close("encoding");
    xml.close("identification");
    layout::defaults(&mut xml, layout);
    // A typed credit wins over the fields above when read back, and is the only
    // place a subtitle without a title survives. Untyped credits are not
    // written: the reader would classify them by position.
    for (kind, text) in [
        ("title", title),
        ("subtitle", subtitle),
        ("composer", composer),
        ("arranger", arranger),
        ("lyricist", lyricist),
        ("rights", copyright),
    ] {
        if let Some(text) = text {
            xml.open("credit", &[("page", "1")]);
            xml.text("credit-type", &[], kind);
            let position = layout::credit_position(layout, kind);
            let attributes: Vec<(&str, &str)> = position
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            xml.text("credit-words", &attributes, text);
            xml.close("credit");
        }
    }
    part_list(&mut xml, parts, groups, &ids);
    // The reader takes the first system's margin and the measure numbering
    // from the first part that has measures.
    let first = parts.iter().position(|part| part.measure_count() > 0);
    for (index, (part, id)) in parts.iter().zip(&ids).enumerate() {
        write_part(&mut xml, part, id, layout, first == Some(index));
    }
    xml.close("score-partwise");
    xml.finish()
}

/// The `id` each part is written under: its own `source_id` where that is a
/// valid, unused XML name, otherwise `P<n>` for the first `n` from its position
/// that no other part holds.
fn part_ids(parts: &[Part]) -> Vec<String> {
    let mut seen = HashSet::new();
    let usable: Vec<bool> = parts
        .iter()
        .map(|part| is_name(&part.source_id) && seen.insert(part.source_id.as_str()))
        .collect();
    let mut taken: HashSet<String> = parts
        .iter()
        .zip(&usable)
        .filter(|(_, usable)| **usable)
        .map(|(part, _)| part.source_id.clone())
        .collect();
    parts
        .iter()
        .zip(usable)
        .enumerate()
        .map(|(index, (part, usable))| {
            if usable {
                return part.source_id.clone();
            }
            let id = (index + 1..)
                .map(|number| format!("P{number}"))
                .find(|id| !taken.contains(id))
                .expect("an unbounded range has an unused number");
            taken.insert(id.clone());
            id
        })
        .collect()
}

/// Whether `text` can be an `xs:ID`, which a `score-part` id is.
fn is_name(text: &str) -> bool {
    let mut characters = text.chars();
    characters
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && characters.all(|next| next.is_alphanumeric() || matches!(next, '_' | '-' | '.'))
}

fn part_list(xml: &mut Xml, parts: &[Part], groups: &[PartGroup], ids: &[String]) {
    xml.open("part-list", &[]);
    // The number each open group started with; a group takes the lowest number
    // no open group holds.
    let mut numbers: Vec<Option<u32>> = vec![None; groups.len()];
    let mut listed = parts.iter().zip(ids);
    for position in 0..=parts.len() {
        // A group ends after the part before `end`; closing the latest-opened
        // first keeps nested groups properly nested.
        for (index, group) in groups.iter().enumerate().rev() {
            if group.end == position
                && let Some(number) = numbers[index].take()
            {
                xml.empty(
                    "part-group",
                    &[("type", "stop"), ("number", &number.to_string())],
                );
            }
        }
        let Some((part, id)) = listed.next() else {
            break;
        };
        for (index, group) in groups.iter().enumerate() {
            if group.first == position {
                let number = (1..)
                    .find(|number| !numbers.contains(&Some(*number)))
                    .expect("an unbounded range has an unused number");
                numbers[index] = Some(number);
                part_group_start(xml, group, number);
            }
        }
        score_part(xml, part, id);
    }
    xml.close("part-list");
}

fn part_group_start(xml: &mut Xml, group: &PartGroup, number: u32) {
    let PartGroup {
        id: _,
        first: _,
        end: _,
        symbol,
        name,
        abbreviation,
        barline,
    } = group;
    xml.open(
        "part-group",
        &[("type", "start"), ("number", &number.to_string())],
    );
    if let Some(name) = name {
        xml.text("group-name", &[], name);
    }
    if let Some(abbreviation) = abbreviation {
        xml.text("group-abbreviation", &[], abbreviation);
    }
    xml.text(
        "group-symbol",
        &[],
        match symbol {
            GroupSymbol::None => "none",
            GroupSymbol::Bracket => "bracket",
            GroupSymbol::Brace => "brace",
            GroupSymbol::Line => "line",
        },
    );
    xml.text("group-barline", &[], if *barline { "yes" } else { "no" });
    xml.close("part-group");
}

fn score_part(xml: &mut Xml, part: &Part, id: &str) {
    let Part {
        id: _,
        source_id: _,
        name,
        abbreviation,
        name_display,
        abbreviation_display,
        print_name,
        print_abbreviation,
        staves,
        spanners: _,
        transpose: _,
        instrument: _,
    } = part;
    xml.open("score-part", &[("id", id)]);
    // The schema requires `part-name`; an empty one reads back as no name.
    // `print-object` sits on the element, so it needs one to sit on.
    for (tag, display_tag, text, display, print) in [
        (
            "part-name",
            "part-name-display",
            name,
            name_display,
            print_name,
        ),
        (
            "part-abbreviation",
            "part-abbreviation-display",
            abbreviation,
            abbreviation_display,
            print_abbreviation,
        ),
    ] {
        let attributes: &[(&str, &str)] = if *print {
            &[]
        } else {
            &[("print-object", "no")]
        };
        xml.text(tag, attributes, text.as_deref().unwrap_or_default());
        if let Some(display) = display {
            write_display(xml, display_tag, display);
        }
    }
    let (drums, unknown) = drums_of(staves);
    let sole = sole_instrument(part);
    if let Some((name, sound)) = sole {
        xml.open("score-instrument", &[("id", &sole_id(id))]);
        xml.text("instrument-name", &[], name);
        if let Some(sound) = sound {
            xml.text("instrument-sound", &[], sound);
        }
        xml.close("score-instrument");
    }
    // A reader takes a part's only instrument for that of every note, so a
    // drum with no known sound needs a second one beside it.
    if unknown && !drums.is_empty() && sole.is_none() {
        xml.open("score-instrument", &[("id", &format!("{id}-I0"))]);
        xml.text("instrument-name", &[], "Drum");
        xml.close("score-instrument");
    }
    for &key in &drums {
        xml.open("score-instrument", &[("id", &note::drum_id(id, key))]);
        xml.text("instrument-name", &[], &format!("Drum {key}"));
        xml.close("score-instrument");
    }
    for &key in &drums {
        xml.open("midi-instrument", &[("id", &note::drum_id(id, key))]);
        xml.text("midi-channel", &[], "10");
        // MusicXML counts the keys from 1.
        xml.text("midi-unpitched", &[], &(u16::from(key) + 1).to_string());
        xml.close("midi-instrument");
    }
    xml.close("score-part");
}

/// A part's name as printed, where a sign of music is an element of its own.
fn write_display(xml: &mut Xml, tag: &str, display: &str) {
    xml.open(tag, &[]);
    let mut run = String::new();
    for character in display.chars() {
        let accidental = match character {
            '\u{266d}' => "flat",
            '\u{266f}' => "sharp",
            '\u{266e}' => "natural",
            '\u{1d12a}' => "double-sharp",
            '\u{1d12b}' => "flat-flat",
            _ => {
                run.push(character);
                continue;
            }
        };
        xml.text("display-text", &[], &std::mem::take(&mut run));
        xml.text("accidental-text", &[], accidental);
    }
    xml.text("display-text", &[], &run);
    xml.close(tag);
}

/// The drum keys the notes of a part's staves name, and whether any unpitched
/// note names none.
fn drums_of(staves: &[Staff]) -> (BTreeSet<u8>, bool) {
    let mut drums = BTreeSet::new();
    let mut unknown = false;
    for note in staves
        .iter()
        .flat_map(|staff| &staff.measures)
        .flat_map(|measure| &measure.voices)
        .flat_map(|voice| &voice.events)
        .filter_map(|event| match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        })
        .flat_map(|chord| {
            let graces = chord.graces.iter().flat_map(|grace| &grace.notes);
            chord.notes.iter().chain(graces)
        })
    {
        match (&note.placement, note::drum_of(&note.placement)) {
            (_, Some(key)) => {
                drums.insert(key);
            }
            (NotePlacement::Unpitched { .. }, None) => unknown = true,
            (NotePlacement::Pitched(_), None) => {}
        }
    }
    (drums, unknown)
}

/// The name and sound of the instrument a part declares for itself, which a
/// change of instrument refers to. A drum part declares its drums instead,
/// unless it changes instrument. Percussion has no sound name, and is declared
/// without one where the part changes from it, so that the others can be named.
fn sole_instrument(part: &Part) -> Option<(&'static str, Option<&'static str>)> {
    let instrument = part.instrument?;
    let row = instrument.row();
    let sound = row.sound_id;
    if sound.is_none() && !(instrument.is_drums() && part.switches()) {
        return None;
    }
    let (drums, unknown) = drums_of(&part.staves);
    // The id of the drum on key 0 is the one the instrument takes.
    let declares = drums.is_empty() && !unknown || part.switches() && !drums.contains(&0);
    declares.then(|| (row.name(NameLanguage::English), sound))
}

fn sole_id(part: &str) -> String {
    format!("{part}-I1")
}

/// What one staff's measure holds at a measure index.
struct Bar<'a> {
    staff: usize,
    number: u32,
    clef: Option<Clef>,
    key: Option<&'a Key>,
    time: Option<&'a TimeSignature>,
    key_hidden: bool,
    time_hidden: bool,
    closing_clef: Option<Clef>,
    switch: Option<&'a InstrumentSwitch>,
    voices: &'a [Voice],
    left_barline: Option<Barline>,
    right_barline: Barline,
    ending_start: Option<&'a [u8]>,
    ending_stop: Option<EndingStop>,
    multiple_rest: Option<u32>,
    repeat_times: Option<u8>,
    hidden: bool,
    style: Option<BarStyle>,
    system_break: Option<Break>,
    staff_size: Option<u16>,
}

/// The metre in force at each measure index: the one a staff last stated, and
/// 4/4 until one does, as the reader assumes.
fn metres(staves: &[Staff], count: usize) -> Vec<TimeSignature> {
    let mut current = TimeSignature::new(4, 4);
    (0..count)
        .map(|index| {
            if let Some(time) = staves
                .iter()
                .find_map(|staff| staff.measures.get(index)?.attributes.time.as_ref())
            {
                current = time.clone();
            }
            current.clone()
        })
        .collect()
}

/// A length in whole notes as a count of `divisions` per quarter note.
fn ticks(whole_notes: Beats, divisions: i64) -> i64 {
    (whole_notes * Beats::from_integer(4 * divisions)).to_integer()
}

/// The least `divisions` that makes every event length and every direction
/// offset of the part a whole number of ticks.
fn divisions(staves: &[Staff], metres: &[TimeSignature]) -> i64 {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let mut divisions = 1;
    let mut include = |whole_notes: Beats| {
        let denominator = *(whole_notes * Beats::from_integer(4)).denom();
        divisions = divisions / gcd(divisions, denominator) * denominator;
    };
    for staff in staves {
        for (measure, time) in staff.measures.iter().zip(metres) {
            for voice in &measure.voices {
                for event in &voice.events {
                    include(event.whole_notes(time));
                    for direction in event.directions() {
                        include(direction.offset);
                    }
                }
            }
        }
    }
    divisions
}

fn write_part(xml: &mut Xml, part: &Part, id: &str, layout: &SourceLayout, first_part: bool) {
    let Part {
        id: _,
        source_id: _,
        name: _,
        abbreviation: _,
        name_display: _,
        abbreviation_display: _,
        print_name: _,
        print_abbreviation: _,
        staves,
        // Resolved by `Spans::of`.
        spanners: _,
        transpose,
        instrument: _,
    } = part;
    let count = part.measure_count();
    // The schema wants a measure in every `part`, so a part with none (a
    // `score-part` the source never filled) is only listed.
    if count == 0 {
        return;
    }
    let metres = metres(staves, count);
    let divisions = divisions(staves, &metres);
    let spans = Spans::of(part, &metres);
    let declared = sole_instrument(part).is_some();

    xml.open("part", &[("id", id)]);
    // What the reader carries from one measure to the next: whether each staff
    // is hidden or in slashes, and the numbers of the ending a stop will close.
    let mut hidden = vec![false; staves.len()];
    // As the `use-stems` and `use-dots` of the `<slash>` in force.
    let mut slashes: Vec<Option<(bool, bool)>> = vec![None; staves.len()];
    let mut open_ending: Option<String> = None;
    for (index, time) in metres.iter().enumerate() {
        let bars: Vec<Bar> = staves
            .iter()
            .enumerate()
            .filter_map(|(staff, held)| {
                let Staff { id: _, measures } = held;
                let Measure {
                    id: _,
                    number,
                    attributes,
                    voices,
                    left_barline,
                    right_barline,
                    ending_start,
                    ending_stop,
                    multiple_rest,
                    repeat_times,
                    hidden_in_source,
                    system_break,
                    part_break: _,
                    staff_size,
                    closing_clef,
                    style,
                } = measures.get(index)?;
                let MeasureAttributes {
                    clef,
                    key,
                    time: stated,
                    key_hidden,
                    time_hidden,
                    switch,
                } = attributes;
                Some(Bar {
                    staff,
                    number: *number,
                    clef: *clef,
                    key: key.as_ref(),
                    time: stated.as_ref(),
                    key_hidden: *key_hidden,
                    time_hidden: *time_hidden,
                    closing_clef: *closing_clef,
                    switch: switch.as_ref(),
                    voices,
                    left_barline: *left_barline,
                    right_barline: *right_barline,
                    ending_start: ending_start.as_deref(),
                    ending_stop: *ending_stop,
                    multiple_rest: *multiple_rest,
                    repeat_times: *repeat_times,
                    hidden: *hidden_in_source,
                    style: *style,
                    system_break: *system_break,
                    staff_size: *staff_size,
                })
            })
            .collect();
        // Every staff holds a measure at each index of a well-formed part; the
        // first that does gives the number and the metre and key every staff
        // shares.
        let lead = &bars[0];

        xml.open("measure", &[("number", &lead.number.to_string())]);
        let first = index == 0;
        // The first measure states no change: what plays there is the part's.
        let switch = lead.switch.filter(|_| !first);
        // A system always starts on the first measure, so it is never broken.
        if first && first_part {
            layout::first_print(xml, layout);
        }
        if !first {
            // The reader ignores `no`, which other programs write without
            // meaning it, so a kept system does not come back.
            let attribute = match lead.system_break {
                Some(Break::System) => Some(("new-system", "yes")),
                Some(Break::Page) => Some(("new-page", "yes")),
                Some(Break::Never) => Some(("new-system", "no")),
                None => None,
            };
            match switch.and_then(|switch| switch.short.as_deref()) {
                Some(short) => {
                    xml.open("print", attribute.as_slice());
                    // An emptied name prints nothing, which is not the same as
                    // leaving the part's own.
                    if short.is_empty() {
                        xml.empty("part-abbreviation-display", &[("print-object", "no")]);
                    } else {
                        write_display(xml, "part-abbreviation-display", short);
                    }
                    xml.close("print");
                }
                None => {
                    if let Some(attribute) = attribute {
                        xml.empty("print", &[attribute]);
                    }
                }
            }
        }
        let clefs: Vec<(usize, Clef)> = bars
            .iter()
            .filter_map(|bar| Some((bar.staff, bar.clef?)))
            .collect();
        // The reader keeps a staff's hidden state until a marker changes it, so
        // only a change is written.
        let hidden_changes: Vec<(usize, bool)> = bars
            .iter()
            .filter(|bar| bar.hidden != hidden[bar.staff])
            .map(|bar| (bar.staff, bar.hidden))
            .collect();
        for (staff, now) in &hidden_changes {
            hidden[*staff] = *now;
        }
        // A slash beat is dotted in a compound metre, so a change of metre
        // can restart a style that goes on.
        let dotted = *time.beat_length().numer() == 3;
        let slash_changes: Vec<(usize, Option<(bool, bool)>)> = bars
            .iter()
            .filter_map(|bar| {
                let now = bar.style.map(|style| match style {
                    BarStyle::Slashes => (false, dotted),
                    BarStyle::Rhythm => (true, false),
                });
                (now != slashes[bar.staff]).then_some((bar.staff, now))
            })
            .collect();
        for &(staff, now) in &slash_changes {
            slashes[staff] = now;
        }
        // An unnumbered element reads back on every staff, so staves share one
        // only when all of them state it and agree; otherwise each staff that
        // states one gets its own with a `number`.
        let keys: Vec<(usize, &Key, bool)> = bars
            .iter()
            .filter_map(|bar| Some((bar.staff, bar.key?, bar.key_hidden)))
            .collect();
        let times: Vec<(usize, &TimeSignature, bool)> = bars
            .iter()
            .filter_map(|bar| Some((bar.staff, bar.time?, bar.time_hidden)))
            .collect();
        if first
            || !keys.is_empty()
            || !times.is_empty()
            || !clefs.is_empty()
            || !hidden_changes.is_empty()
            || !slash_changes.is_empty()
            || lead.multiple_rest.is_some()
            || lead.staff_size.is_some()
            || switch.is_some()
        {
            xml.open("attributes", &[]);
            if first {
                xml.text("divisions", &[], &divisions.to_string());
            }
            if let Some(&(_, key, hidden)) = keys.first() {
                if keys.len() == staves.len()
                    && keys
                        .iter()
                        .all(|&(_, other, h)| other == key && h == hidden)
                {
                    write_key(xml, key, hidden, None);
                } else {
                    for &(staff, key, hidden) in &keys {
                        write_key(xml, key, hidden, Some(staff));
                    }
                }
            }
            if let Some(&(_, time, hidden)) = times.first() {
                if times.len() == staves.len()
                    && times
                        .iter()
                        .all(|&(_, other, h)| other == time && h == hidden)
                {
                    write_time(xml, time, hidden, None);
                } else {
                    for &(staff, time, hidden) in &times {
                        write_time(xml, time, hidden, Some(staff));
                    }
                }
            }
            if first && staves.len() > 1 {
                xml.text("staves", &[], &staves.len().to_string());
            }
            for (staff, clef) in &clefs {
                write_clef(xml, staves.len() > 1, *staff, clef);
            }
            // One element per staff, holding the hidden change and the size:
            // the layout's scale on the first measure, and the page size
            // wherever the model changes it.
            let size = layout::staff_size(layout, lead.staff_size)
                .filter(|_| first || lead.staff_size.is_some());
            for staff in 0..staves.len() {
                let change = hidden_changes
                    .iter()
                    .find(|(changed, _)| *changed == staff)
                    .map(|(_, now)| *now);
                if size.is_none() && change.is_none() {
                    continue;
                }
                let number = (staff + 1).to_string();
                let mut attributes = vec![("number", number.as_str())];
                if let Some(now) = change {
                    attributes.push(("print-object", if now { "no" } else { "yes" }));
                }
                match &size {
                    Some(size) => {
                        xml.open("staff-details", &attributes);
                        xml.text("staff-size", &[], size);
                        xml.close("staff-details");
                    }
                    None => xml.empty("staff-details", &attributes),
                }
            }
            // A change states concert pitch too, or the transposition before
            // it would go on.
            let stated = match switch {
                Some(switch) => Some(switch.transpose.unwrap_or_default()),
                None => transpose.filter(|_| first),
            };
            if let Some(transpose) = stated {
                write_transpose(xml, &transpose);
            }
            // The reader stamps the count on every staff of the part.
            if let Some(count) = lead.multiple_rest {
                xml.open("measure-style", &[]);
                xml.text("multiple-rest", &[], &count.to_string());
                xml.close("measure-style");
            }
            let yes = |is: bool| if is { "yes" } else { "no" };
            for &(staff, now) in &slash_changes {
                let number = (staff + 1).to_string();
                xml.open("measure-style", &[("number", &number)]);
                match now {
                    Some((stems, dots)) => xml.empty(
                        "slash",
                        &[
                            ("type", "start"),
                            ("use-dots", yes(dots)),
                            ("use-stems", yes(stems)),
                        ],
                    ),
                    None => xml.empty("slash", &[("type", "stop")]),
                }
                xml.close("measure-style");
            }
            xml.close("attributes");
        }
        // It names the part's `score-instrument`, so a part that declares none
        // cannot say which instrument takes over.
        if let Some(sound) = switch
            .filter(|_| declared)
            .and_then(|switch| switch.instrument?.row().sound_id)
        {
            xml.open("sound", &[]);
            xml.open("instrument-change", &[("id", &sole_id(id))]);
            xml.text("instrument-sound", &[], sound);
            xml.close("instrument-change");
            xml.close("sound");
        }
        // The reader keeps a left barline and an ending's start from the last
        // left `<barline>` of the bar, so both go in one element.
        let started = lead.ending_start.map(|numbers| {
            let numbers: Vec<String> = numbers.iter().map(u8::to_string).collect();
            numbers.join(", ")
        });
        write_left_barline(xml, lead.left_barline, started.as_deref());
        if started.is_some() {
            open_ending = started;
        }

        // The cursor is where the reader's own stands: every note moves it, so
        // each voice and each staff after the first begins by backing up to the
        // start of the bar. Where voices numbered alike cross staves, the
        // reader tells them apart by these backups and takes their staves in
        // the order written here.
        let mut cursor = 0;
        for bar in &bars {
            // A direction the reader finds after a staff's last note lands on
            // that staff's latest event, however far from it it falls. So the
            // directions of that event are written there, after the last
            // note, when any of them falls after it.
            let mut latest: Option<(usize, usize, i64)> = None;
            for (voice_index, voice) in bar.voices.iter().enumerate() {
                let mut onset = 0;
                for (position, event) in voice.events.iter().enumerate() {
                    if latest.is_none_or(|(.., best)| onset > best) {
                        latest = Some((voice_index, position, onset));
                    }
                    onset += ticks(event.whole_notes(time), divisions);
                }
            }
            let deferred = latest.filter(|&(voice_index, position, _)| {
                bar.voices[voice_index].events[position]
                    .directions()
                    .iter()
                    .any(|held| held.offset > Beats::from_integer(0))
            });
            let deferred_at = deferred.map(|(voice_index, position, _)| (voice_index, position));
            for (voice_index, voice) in bar.voices.iter().enumerate() {
                let Voice { number, events } = voice;
                if cursor > 0 {
                    xml.open("backup", &[]);
                    xml.text("duration", &[], &cursor.to_string());
                    xml.close("backup");
                    cursor = 0;
                }
                for (position, event) in events.iter().enumerate() {
                    // At the start of a bar a clef is the staff's opening one,
                    // and the reader takes it as that.
                    if cursor > 0
                        && let Some(clef) = event.clef_change()
                    {
                        xml.open("attributes", &[]);
                        write_clef(xml, staves.len() > 1, bar.staff, &clef);
                        xml.close("attributes");
                    }
                    let length = ticks(event.whole_notes(time), divisions);
                    let place = Place {
                        measure: index,
                        staff: bar.staff,
                        voice: *number,
                        event: position,
                        grace: None,
                        note: None,
                    };
                    let slot = Slot {
                        layout,
                        part: id,
                        staff: bar.staff,
                        voice: *number,
                        length,
                        place,
                        spans: &spans,
                    };
                    // A direction goes in front of the event it hangs on, which
                    // is the one the reader gives it to, unless it belongs to
                    // the end of the bar (below).
                    if deferred_at != Some((voice_index, position)) {
                        for held in event.directions() {
                            let offset = ticks(held.offset, divisions);
                            direction::write(xml, held, bar.staff, *number, offset);
                        }
                    }
                    // The reader places a line by the moments these stand at,
                    // and of several chords there takes the one next to it.
                    direction::octave_lines(
                        xml,
                        spans.at(place),
                        bar.staff,
                        *number,
                        divisions,
                        true,
                    );
                    // The second chord of a two-chord tremolo closes it with the
                    // stroke count of the first, which alone holds the mark.
                    let tremolo_stop = voice
                        .tremolo_pair_of(position)
                        .filter(|(opening, _)| *opening != position)
                        .and_then(|(opening, _)| match &events[opening] {
                            Event::Chord(chord) => chord.tremolo,
                            Event::Rest(_) => None,
                        })
                        .map(|tremolo| tremolo.strokes);
                    match event {
                        Event::Chord(chord) => note::chord(xml, &slot, chord, tremolo_stop),
                        Event::Rest(rest) => note::rest(xml, &slot, rest),
                    }
                    direction::octave_lines(
                        xml,
                        spans.at(place),
                        bar.staff,
                        *number,
                        divisions,
                        false,
                    );
                    cursor += length;
                }
            }
            if let Some((voice_index, position, onset)) = deferred {
                let Voice { number, events } = &bar.voices[voice_index];
                for held in events[position].directions() {
                    // Where it falls, from where the cursor stands.
                    let offset = onset + ticks(held.offset, divisions) - cursor;
                    direction::write(xml, held, bar.staff, *number, offset);
                }
            }
            // A clef after the staff's last note is the one that closes the
            // part. At the start of a bar it would be read as an opening
            // clef, so a staff with no notes is moved on by a tick first.
            if index + 1 == count
                && let Some(clef) = &bar.closing_clef
            {
                if cursor == 0 {
                    xml.open("forward", &[]);
                    xml.text("duration", &[], "1");
                    xml.close("forward");
                    cursor = 1;
                }
                xml.open("attributes", &[]);
                write_clef(xml, staves.len() > 1, bar.staff, clef);
                xml.close("attributes");
            }
        }
        // An ending's stop must name numbers too; those of the ending it closes.
        let closes = lead.ending_stop.map(|stop| {
            let numbers = open_ending.take().unwrap_or_else(|| "1".to_owned());
            (stop, numbers)
        });
        write_right_barline(xml, lead, closes);
        xml.close("measure");
    }
    xml.close("part");
}

/// The reader keeps only a repeat opening as a left barline.
fn write_left_barline(xml: &mut Xml, barline: Option<Barline>, ending: Option<&str>) {
    let repeat = match barline {
        Some(Barline::RepeatStart) => true,
        Some(
            Barline::Regular
            | Barline::Double
            | Barline::Final
            | Barline::None
            | Barline::RepeatEnd,
        )
        | None => false,
    };
    if !repeat && ending.is_none() {
        return;
    }
    xml.open("barline", &[("location", "left")]);
    if let Some(numbers) = ending {
        xml.empty("ending", &[("number", numbers), ("type", "start")]);
    }
    if repeat {
        xml.empty("repeat", &[("direction", "forward")]);
    }
    xml.close("barline");
}

/// One right `<barline>` per measure, and only where it says something: a
/// second one would reset the ending and the repeat of the first.
fn write_right_barline(xml: &mut Xml, bar: &Bar, closes: Option<(EndingStop, String)>) {
    // A repeat decides the barline by itself, so it has no style beside it.
    let (style, repeat) = match bar.right_barline {
        Barline::Regular | Barline::RepeatStart => (None, false),
        Barline::Double => (Some("light-light"), false),
        Barline::Final => (Some("light-heavy"), false),
        Barline::None => (Some("none"), false),
        Barline::RepeatEnd => (None, true),
    };
    if style.is_none() && !repeat && closes.is_none() {
        return;
    }
    xml.open("barline", &[("location", "right")]);
    if let Some(style) = style {
        xml.text("bar-style", &[], style);
    }
    if let Some((stop, numbers)) = &closes {
        let kind = match stop {
            EndingStop::Hooked => "stop",
            EndingStop::Open => "discontinue",
        };
        xml.empty("ending", &[("number", numbers), ("type", kind)]);
    }
    if repeat {
        let times = bar.repeat_times.map(|times| times.to_string());
        let mut attributes = vec![("direction", "backward")];
        if let Some(times) = &times {
            attributes.push(("times", times));
        }
        xml.empty("repeat", &attributes);
    }
    xml.close("barline");
}

/// `staff` numbers the element when only that staff states it.
fn write_key(xml: &mut Xml, key: &Key, hidden: bool, staff: Option<usize>) {
    let number = staff.map(|staff| (staff + 1).to_string());
    let mut attributes: Vec<(&str, &str)> = number
        .iter()
        .map(|number| ("number", number.as_str()))
        .collect();
    if hidden {
        attributes.push(("print-object", "no"));
    }
    xml.open("key", &attributes);
    match key {
        Key::Fifths(fifths) => xml.text("fifths", &[], &fifths.to_string()),
        Key::Custom(accidentals) => {
            for (step, accidental) in accidentals {
                xml.text("key-step", &[], step.as_str());
                let semitones = f64::from(accidental.quarters()) / 2.0;
                xml.text("key-alter", &[], &semitones.to_string());
                xml.text("key-accidental", &[], accidental_name(*accidental));
            }
        }
    }
    xml.close("key");
}

/// `staff` numbers the element when only that staff states it.
fn write_time(xml: &mut Xml, time: &TimeSignature, hidden: bool, staff: Option<usize>) {
    let number = staff.map(|staff| (staff + 1).to_string());
    let number = number.as_deref();
    match time {
        TimeSignature::Measured {
            groups,
            beat_type,
            symbol,
        } => {
            let symbol = match symbol {
                TimeSymbol::Numeric => None,
                TimeSymbol::Common => Some("common"),
                TimeSymbol::Cut => Some("cut"),
            };
            let mut attributes: Vec<(&str, &str)> = number
                .map(|number| ("number", number))
                .into_iter()
                .chain(symbol.map(|symbol| ("symbol", symbol)))
                .collect();
            if hidden {
                attributes.push(("print-object", "no"));
            }
            xml.open("time", &attributes);
            let beats: Vec<String> = groups.iter().map(u8::to_string).collect();
            xml.text("beats", &[], &beats.join("+"));
            xml.text("beat-type", &[], &beat_type.to_string());
        }
        TimeSignature::Free => {
            let mut attributes: Vec<(&str, &str)> = number
                .map(|number| ("number", number))
                .into_iter()
                .collect();
            if hidden {
                attributes.push(("print-object", "no"));
            }
            xml.open("time", &attributes);
            xml.empty("senza-misura", &[]);
        }
    }
    xml.close("time");
}

/// `numbered` is false for a part with one staff, whose clef needs no number.
fn write_clef(xml: &mut Xml, numbered: bool, staff: usize, clef: &Clef) {
    let Clef {
        shape,
        line,
        octave_change,
    } = clef;
    let number = (staff + 1).to_string();
    let attributes: &[(&str, &str)] = if numbered {
        &[("number", &number)]
    } else {
        &[]
    };
    xml.open("clef", attributes);
    xml.text(
        "sign",
        &[],
        match shape {
            ClefShape::G => "G",
            ClefShape::F => "F",
            ClefShape::C => "C",
            ClefShape::Percussion => "percussion",
        },
    );
    xml.text("line", &[], &line.to_string());
    if *octave_change != 0 {
        xml.text("clef-octave-change", &[], &octave_change.to_string());
    }
    xml.close("clef");
}

fn write_transpose(xml: &mut Xml, transpose: &Transpose) {
    let Transpose {
        chromatic,
        diatonic,
        octave_change,
    } = transpose;
    xml.open("transpose", &[]);
    xml.text("diatonic", &[], &diatonic.to_string());
    xml.text("chromatic", &[], &chromatic.to_string());
    if *octave_change != 0 {
        xml.text("octave-change", &[], &octave_change.to_string());
    }
    xml.close("transpose");
}

fn accidental_name(accidental: Accidental) -> &'static str {
    match accidental {
        Accidental::DoubleFlat => "flat-flat",
        Accidental::Flat => "flat",
        Accidental::Natural => "natural",
        Accidental::Sharp => "sharp",
        Accidental::DoubleSharp => "double-sharp",
        Accidental::QuarterSharp => "quarter-sharp",
        Accidental::ThreeQuarterSharp => "three-quarters-sharp",
        Accidental::QuarterFlat => "quarter-flat",
        Accidental::ThreeQuarterFlat => "three-quarters-flat",
        Accidental::NaturalUp => "natural-up",
        Accidental::NaturalDown => "natural-down",
        Accidental::SharpUp => "sharp-up",
        Accidental::SharpDown => "sharp-down",
        Accidental::FlatUp => "flat-up",
        Accidental::FlatDown => "flat-down",
    }
}
