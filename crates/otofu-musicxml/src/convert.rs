//! Interpretation of a MusicXML element tree as a score.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

use otofu_model::score::{is_dynamic_name, smufl_dynamic_letters};
use otofu_model::{
    Accidental, Arpeggio, Articulation, BarStyle, Barline, BeamAction, Beats, Break, BreathShape,
    CaesuraShape, Chord, ChordKind, Clef, ClefShape, Degree, DegreeKind, Direction, DirectionAlign,
    DirectionKind, Duration, Enclosure, EndingStop, Event, Fermata, FermataShape, Fingering,
    GlissandoLine, Grace, GroupSymbol, Hairpin, Harmony, HarmonyNote, Id, Instrument,
    InstrumentSwitch, Key, LineEnd, Lyric, LyricAlign, Measure, MeasureAttributes, Note,
    NotePlacement, NoteValue, NoteheadShape, Ornament, OrnamentKind, Part, PartGroup, Pitch,
    Placement, QuarterForm, Rest, RollDirection, Score, ScoreInfo, SlideLength, SpannerKind, Staff,
    StemDirection, Step, Syllabic, TimeSignature, TimeSymbol, Transpose, Tremolo, TupletBracket,
    TupletNumber, TupletRatio, TupletStyle, Voice,
};

use crate::error::MusicXmlError;
use crate::lengths;
use crate::spanner::{Curves, EndKey, OctaveLine, Place, SpannerEnd};
use crate::tree::Element;

/// Builds a score from the root element of a MusicXML document.
///
/// The curve ends are handed back beside the score rather than written into
/// it: a spanner names its ends by id, and nothing has one until the score
/// adopts it. See [`crate::spanner`].
/// The steps of a key whose sign is a quarter tone over a `<key-alter>` in whole
/// semitones, or none: each with what that states and what the sign does, in
/// quarter tones.
type OverruledSteps = Vec<(Step, i8, i8)>;

/// Those of one part, by the bar and the staff whose key has them. See
/// `pitch_by_sign`.
pub(crate) type OverruledKeys = BTreeMap<(usize, usize), OverruledSteps>;

/// The score, and for each of its parts the curves still to be joined and the
/// keys whose signs their numbers contradict.
type Read = (Score, Vec<Curves>, Vec<OverruledKeys>);

pub(crate) fn score_from_root(root: &Element) -> Result<Read, MusicXmlError> {
    // A `score-timewise` root has been regrouped as partwise by now.
    if root.name != "score-partwise" {
        return Err(MusicXmlError::UnexpectedRoot(root.name.clone()));
    }

    // MuseScore writes a direction's `default-x` as a distance from the
    // direction's own moment; Finale writes it from the start of the measure.
    let from_moment = root
        .child("identification")
        .and_then(|identification| identification.child("encoding"))
        .is_some_and(|encoding| {
            encoding
                .children("software")
                .filter_map(Element::text)
                .any(|software| software.trim_start().starts_with("MuseScore"))
        });

    let mut parts = declared_parts(root);
    let mut curves = vec![Curves::default(); parts.len()];
    let mut changes: Vec<BTreeMap<usize, Stated>> = Vec::new();
    changes.resize_with(parts.len(), BTreeMap::new);
    let mut keys = vec![OverruledKeys::new(); parts.len()];
    for element in root.children("part") {
        let id = element.attribute("id").unwrap_or_default();
        let index = match parts.iter().position(|part| part.source_id == id) {
            Some(index) => index,
            // A `<part>` without a matching `<score-part>` still carries music,
            // so it is kept rather than dropped.
            None => {
                parts.push(Part {
                    source_id: id.to_owned(),
                    ..Part::default()
                });
                curves.push(Curves::default());
                changes.push(BTreeMap::new());
                keys.push(OverruledKeys::new());
                parts.len() - 1
            }
        };
        let drums = declared_drums(root, id);
        // A part that changes instrument and has drums declares them beside
        // the instrument it changes.
        let beside = beside_drums(root, id, &drums);
        let (read, stated, overruled) = read_part(element, &mut parts[index], drums, from_moment)?;
        keys[index] = overruled;
        // A change to an instrument with no sound name states its transposition
        // alone.
        if stated
            .values()
            .any(|stated| stated.instrument.is_some() || stated.transpose.is_some())
        {
            parts[index].instrument = parts[index].instrument.or(beside);
        }
        changes[index] = stated;
        curves[index].ends.extend(read.ends);
        curves[index].octave_lines.extend(read.octave_lines);
    }

    let mut score = Score {
        info: read_info(root),
        groups: declared_groups(root),
        parts,
        ..Score::default()
    };
    // Once the score is whole: what plays a part may be told by its group's
    // name.
    for (at, stated) in changes.into_iter().enumerate() {
        state_switches(&mut score, at, stated);
    }
    Ok((score, curves, keys))
}

/// The bracketed families named by `part-list`.
///
/// `<part-group>` marks its ends in among the parts rather than enclosing
/// them, and a `number` tells overlapping groups apart, so the list is walked
/// in order with one open group per number. A group left open at the end of
/// the list runs to the last part, which is what an exporter that forgot the
/// closing tag meant.
fn declared_groups(root: &Element) -> Vec<PartGroup> {
    let Some(list) = root.child("part-list") else {
        return Vec::new();
    };
    let mut groups = Vec::new();
    let mut open: Vec<(String, usize, PartGroup)> = Vec::new();
    let mut part = 0;
    for child in &list.children {
        match child.name.as_str() {
            "score-part" => part += 1,
            "part-group" => {
                let number = child.attribute("number").unwrap_or("1").to_owned();
                match child.attribute("type") {
                    Some("start") => {
                        let mut group = read_group(child);
                        group.first = part;
                        open.push((number, groups.len(), group));
                        groups.push(PartGroup::default());
                    }
                    Some("stop") => {
                        if let Some(index) = open.iter().rposition(|(key, _, _)| *key == number) {
                            let (_, slot, mut group) = open.remove(index);
                            group.end = part;
                            groups[slot] = group;
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    for (_, slot, mut group) in open {
        group.end = part;
        groups[slot] = group;
    }
    // A group of one part draws nothing worth keeping unless it is named:
    // Finale labels a staff holding two players ("1 / 2") that way. One of no
    // parts says nothing at all. The symbol goes too: a brace or bracket
    // around one part would be drawn beside the part's own brace.
    groups.retain(|group| {
        group.len() > 1
            || (group.len() == 1 && (group.name.is_some() || group.abbreviation.is_some()))
    });
    for group in groups.iter_mut().filter(|group| group.len() == 1) {
        group.symbol = GroupSymbol::None;
    }
    groups
}

fn read_group(element: &Element) -> PartGroup {
    PartGroup {
        symbol: match element.child_text("group-symbol") {
            Some("bracket") => GroupSymbol::Bracket,
            Some("brace") => GroupSymbol::Brace,
            Some("line") | Some("square") => GroupSymbol::Line,
            _ => GroupSymbol::None,
        },
        // The display form is what the source prints; the plain name is the
        // fallback an exporter writes for readers that ignore the display.
        name: read_display(element, "group-name-display")
            .or_else(|| element.child_text("group-name").map(str::to_owned)),
        abbreviation: read_display(element, "group-abbreviation-display")
            .or_else(|| element.child_text("group-abbreviation").map(str::to_owned)),
        // MusicXML's default is that barlines stop at each part.
        barline: element.child_text("group-barline") == Some("yes"),
        ..PartGroup::default()
    }
}

/// Whether the child `tag` of a `score-part` is printed; a part may be named
/// without the name being drawn beside the systems.
fn prints(element: &Element, tag: &str) -> bool {
    element
        .child(tag)
        .is_none_or(|child| child.attribute("print-object") != Some("no"))
}

/// The printed form of a part's name, from the `display` child of its
/// `score-part`: the pieces in the order written, with a flat, sharp or natural
/// spelled as the sign a plain-text name cannot hold.
///
/// The text is taken as written, so a line break or a space at the end of a
/// piece (one before an accidental, say) is kept.
fn read_display(element: &Element, display: &str) -> Option<String> {
    let mut printed = String::new();
    for piece in element.child(display)?.children_all() {
        match piece.name() {
            "display-text" => printed.push_str(piece.raw_text()),
            "accidental-text" => printed.push(match piece.text() {
                Some("flat") => '\u{266d}',
                Some("sharp") => '\u{266f}',
                Some("natural") => '\u{266e}',
                Some("double-sharp") => '\u{1d12a}',
                Some("flat-flat") => '\u{1d12b}',
                _ => continue,
            }),
            _ => {}
        }
    }
    (!printed.is_empty()).then_some(printed)
}

/// The parts named by `part-list`, in the order the score presents them.
fn declared_parts(root: &Element) -> Vec<Part> {
    let Some(list) = root.child("part-list") else {
        return Vec::new();
    };
    list.children("score-part")
        .map(|element| Part {
            id: Id::UNASSIGNED,
            source_id: element.attribute("id").unwrap_or_default().to_owned(),
            name: element.child_text("part-name").map(str::to_owned),
            abbreviation: element.child_text("part-abbreviation").map(str::to_owned),
            name_display: read_display(element, "part-name-display"),
            abbreviation_display: read_display(element, "part-abbreviation-display"),
            print_name: prints(element, "part-name"),
            print_abbreviation: prints(element, "part-abbreviation"),
            staves: Vec::new(),
            spanners: Vec::new(),
            transpose: None,
            instrument: declared_instrument(element),
        })
        .collect()
}

/// The instrument a `score-part` states by MusicXML's name for its sound.
/// `None` unless every `score-instrument` names the same one: a part with
/// several sounds, as drum parts have, is no single instrument.
fn declared_instrument(part: &Element) -> Option<Instrument> {
    let mut sounds = part
        .children("score-instrument")
        .map(|instrument| instrument.child_text("instrument-sound"));
    let sound = sounds.next()??;
    if !sounds.all(|other| other == Some(sound)) {
        return None;
    }
    instrument_by_sound(sound)
}

/// The instrument the part `id` declares beside its drums, which are those
/// with a key in `drums`: `None` unless all the others name one sound.
fn beside_drums(
    root: &Element,
    id: &str,
    drums: &BTreeMap<String, Option<u8>>,
) -> Option<Instrument> {
    let part = root
        .child("part-list")?
        .children("score-part")
        .find(|part| part.attribute("id") == Some(id))?;
    let mut sounds = part
        .children("score-instrument")
        .filter(|instrument| {
            let id = instrument.attribute("id");
            id.is_none_or(|id| drums.get(id).copied().flatten().is_none())
        })
        .map(|instrument| instrument.child_text("instrument-sound"));
    let sound = sounds.next()??;
    if !sounds.all(|other| other == Some(sound)) {
        return None;
    }
    instrument_by_sound(sound)
}

/// The instrument MusicXML's standard name for a sound stands for.
fn instrument_by_sound(sound: &str) -> Option<Instrument> {
    Instrument::all()
        .iter()
        .find(|row| row.sound_id == Some(sound))
        .map(|row| row.instrument)
}

/// The General MIDI drum key of each instrument the part `id` declares, by the
/// instrument's own id; `None` for one that states no key.
fn declared_drums(root: &Element, id: &str) -> BTreeMap<String, Option<u8>> {
    let Some(part) = root.child("part-list").and_then(|list| {
        list.children("score-part")
            .find(|part| part.attribute("id") == Some(id))
    }) else {
        return BTreeMap::new();
    };
    let mut drums: BTreeMap<String, Option<u8>> = part
        .children("score-instrument")
        .filter_map(|instrument| Some((instrument.attribute("id")?.to_owned(), None)))
        .collect();
    for midi in part.children("midi-instrument") {
        // MusicXML counts the keys from 1.
        let key = midi
            .child_text("midi-unpitched")
            .and_then(|text| text.parse::<u8>().ok())
            .filter(|key| (1..=128).contains(key))
            .map(|key| key - 1);
        if let (Some(instrument), Some(key)) = (midi.attribute("id"), key) {
            drums.insert(instrument.to_owned(), Some(key));
        }
    }
    drums
}

fn read_info(root: &Element) -> ScoreInfo {
    // Exporters that treat the file as a single movement often fill in
    // `movement-title` and leave the work untitled.
    let work_title = root
        .child("work")
        .and_then(|work| work.child_text("work-title"));
    let movement = root.child_text("movement-title");
    let (title, subtitle) = match (work_title, movement) {
        (Some(work), Some(movement)) => (Some(work), Some(movement)),
        (work, movement) => (work.or(movement), None),
    };

    let creator = |what: &str| {
        root.child("identification")
            .into_iter()
            .flat_map(|identification| identification.children("creator"))
            .find(|creator| creator.attribute("type") == Some(what))
            .and_then(Element::text)
            .map(str::to_owned)
    };
    let mut info = ScoreInfo {
        id: Id::UNASSIGNED,
        title: title.map(str::to_owned),
        subtitle: subtitle.map(str::to_owned),
        composer: creator("composer"),
        arranger: creator("arranger"),
        lyricist: creator("lyricist"),
        copyright: root
            .child("identification")
            .and_then(|identification| identification.child_text("rights"))
            .map(str::to_owned),
    };

    // A `<credit>` is what the exporter actually laid out on the page, so it
    // overrides what the semantic fields said: a typed one names itself, and
    // an untyped one is classified below by where it sits (Finale v27 omits
    // `<credit-type>` on roughly half of a real sample set, but still lays
    // the same four kinds of text out at the same four spots). Page 1 is the
    // only page a title/composer/etc. credit can state; later pages repeat
    // it as a running head.
    let credits: Vec<(&str, Vec<String>)> = root
        .children("credit")
        .filter(|credit| matches!(credit.attribute("page"), None | Some("1")))
        .filter_map(|credit| {
            let credit_type = credit.child_text("credit-type")?;
            let lines = credit_lines(credit);
            (!lines.is_empty()).then_some((credit_type, lines))
        })
        .collect();
    let has_subtitle_credit = credits.iter().any(|(kind, _)| *kind == "subtitle");
    let has_typed_title = credits.iter().any(|(kind, _)| *kind == "title");
    let has_typed_composer = credits.iter().any(|(kind, _)| *kind == "composer");
    let has_typed_lyricist = credits.iter().any(|(kind, _)| *kind == "lyricist");
    let has_typed_rights = credits.iter().any(|(kind, _)| *kind == "rights");
    // A title credit's second line is Finale's way of stacking a subtitle
    // under the title in one text block; an explicit `subtitle` credit, if
    // the file has one, is what the source actually meant and wins.
    let mut subtitle_from_title = None;
    for (credit_type, lines) in credits {
        let joined = || join_credit_lines(&lines);
        match credit_type {
            "title" => {
                info.title = Some(lines[0].clone());
                if lines.len() > 1 {
                    subtitle_from_title = Some(join_credit_lines(&lines[1..]));
                }
            }
            "subtitle" => info.subtitle = Some(joined()),
            "composer" => info.composer = Some(joined()),
            "arranger" => info.arranger = Some(joined()),
            "lyricist" => info.lyricist = Some(joined()),
            "rights" => info.copyright = Some(joined()),
            _ => {}
        }
    }
    let mut first_subtitle_part = subtitle_from_title;
    let mut other_subtitle_parts: Vec<String> = Vec::new();
    if let Some(layout) = read_page_layout(root) {
        let mut title_group: Vec<(f64, f64, Vec<String>)> = Vec::new();
        let mut composer_lines = None;
        let mut lyricist_lines = None;
        let mut rights_lines = None;
        for credit in root.children("credit") {
            if !matches!(credit.attribute("page"), None | Some("1"))
                || credit.child("credit-type").is_some()
            {
                continue;
            }
            let Some(position) = locate_untyped_credit(credit, &layout) else {
                continue;
            };
            let lines = credit_lines(credit);
            if lines.is_empty() {
                continue;
            }
            match position.placement {
                CreditPlacement::Title => title_group.push((position.y, position.font_size, lines)),
                CreditPlacement::Composer => {
                    composer_lines.get_or_insert(lines);
                }
                CreditPlacement::Lyricist => {
                    lyricist_lines.get_or_insert(lines);
                }
                CreditPlacement::Rights => {
                    rights_lines.get_or_insert(lines);
                }
            }
        }

        // With no typed title, the largest of the centred top-of-page
        // credits is elected the title; a second line inside it becomes the
        // start of the subtitle, exactly as a typed title's second line
        // does. A `<work-title>`/`<movement-title>` fallback does not count:
        // a credit, typed or placed, is what the exporter actually laid on
        // the page, so it still wins over that guess.
        if !has_typed_title
            && let Some(elected) = title_group
                .iter()
                .enumerate()
                .max_by(|(_, (_, a, _)), (_, (_, b, _))| a.total_cmp(b))
                .map(|(index, _)| index)
        {
            let (_, _, lines) = title_group.remove(elected);
            info.title = Some(lines[0].clone());
            if lines.len() > 1 {
                first_subtitle_part = Some(join_credit_lines(&lines[1..]));
            }
        }
        // Whatever centred top-of-page credits are left, top to bottom, are
        // separate lines an exporter placed under the title.
        title_group.sort_by(|(y1, ..), (y2, ..)| y2.total_cmp(y1));
        other_subtitle_parts = title_group
            .into_iter()
            .map(|(_, _, lines)| join_credit_lines(&lines))
            .collect();

        if !has_typed_composer && let Some(lines) = composer_lines {
            info.composer = Some(join_credit_lines(&lines));
        }
        if !has_typed_lyricist && let Some(lines) = lyricist_lines {
            info.lyricist = Some(join_credit_lines(&lines));
        }
        if !has_typed_rights && let Some(lines) = rights_lines {
            info.copyright = Some(join_credit_lines(&lines));
        }
    }

    let mut subtitle_parts: Vec<String> = first_subtitle_part.into_iter().collect();
    subtitle_parts.extend(other_subtitle_parts);
    if !has_subtitle_credit && !subtitle_parts.is_empty() {
        info.subtitle = Some(subtitle_parts.join(" "));
    }
    info
}

/// A page's printable size, in tenths, as declared by `<defaults>`.
///
/// Untyped credits are placed by page position, which needs both axes; a file
/// without this is a file the reader cannot classify an untyped credit in,
/// so it is left as the semantic fields alone describe it.
struct PageLayout {
    height: f64,
    width: f64,
}

fn read_page_layout(root: &Element) -> Option<PageLayout> {
    let layout = root.child("defaults")?.child("page-layout")?;
    Some(PageLayout {
        height: layout.child_text("page-height")?.parse().ok()?,
        width: layout.child_text("page-width")?.parse().ok()?,
    })
}

/// What an untyped credit's page position says it is.
enum CreditPlacement {
    Title,
    Composer,
    Lyricist,
    Rights,
}

/// An untyped credit's placement, plus what electing a title among several
/// needs: how far down the page it sits and the size of its largest text.
struct CreditPosition {
    placement: CreditPlacement,
    y: f64,
    font_size: f64,
}

/// Classifies an untyped credit by where its first run sits on the page: top
/// quarter and centred is a title/subtitle, top quarter and right-aligned is
/// the composer, top quarter and left-aligned is the lyricist, bottom tenth
/// and centred is the rights line. Anything else is not placed clearly enough
/// to guess, and is left alone.
fn locate_untyped_credit(credit: &Element, layout: &PageLayout) -> Option<CreditPosition> {
    let run = credit.child("credit-words")?;
    let y: f64 = run.attribute("default-y")?.parse().ok()?;
    let x: Option<f64> = run
        .attribute("default-x")
        .and_then(|text| text.parse().ok());
    // `halign`, when a run states it, overrides the position `justify` implies
    // by default (MusicXML's own rule for the two attributes): a composer
    // credit that Finale centre-justifies for its own text layout but places
    // with `halign="right"` sits on the right, not in the middle.
    let align = run.attribute("halign").or_else(|| run.attribute("justify"));
    let centred = align == Some("center")
        || x.is_some_and(|x| (x - layout.width / 2.0).abs() <= layout.width * 0.1);
    let right = align == Some("right") || x.is_some_and(|x| x > layout.width * 2.0 / 3.0);
    let left = align == Some("left") || x.is_some_and(|x| x < layout.width / 3.0);
    let placement = if y > layout.height * 0.75 {
        if centred {
            CreditPlacement::Title
        } else if right {
            CreditPlacement::Composer
        } else if left {
            CreditPlacement::Lyricist
        } else {
            return None;
        }
    } else if y < layout.height * 0.1 && centred {
        CreditPlacement::Rights
    } else {
        return None;
    };
    let font_size = run
        .attribute("font-size")
        .and_then(|text| text.parse().ok())
        .unwrap_or(0.0);
    Some(CreditPosition {
        placement,
        y,
        font_size,
    })
}

/// A credit's text, as the lines its runs spell out.
///
/// Runs are read raw (not [`Element::text`]'s trimmed form) because a run can
/// be nothing but a line break, which is how an exporter stacks a subtitle
/// under a title in one `<credit>`. The raw runs are joined into one string,
/// a space inserted at any run boundary that has no whitespace of its own, and
/// the result is split into lines and trimmed.
fn credit_lines(credit: &Element) -> Vec<String> {
    let mut text = String::new();
    for run in credit.children("credit-words") {
        let raw = run.raw_text();
        let joins_without_gap = text.chars().next_back().is_none_or(char::is_whitespace)
            || raw.chars().next().is_none_or(char::is_whitespace);
        if !text.is_empty() && !joins_without_gap {
            text.push(' ');
        }
        text.push_str(raw);
    }
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Joins credit lines with a space, except that an ordinal suffix on a line
/// of its own is glued to the number before it.
///
/// Exporters write a superscript ordinal ("3" then "rd") as separate runs that
/// end up on separate lines, which a plain join would spell "3 rd".
fn join_credit_lines(lines: &[String]) -> String {
    let mut joined = String::new();
    for line in lines {
        let is_ordinal_suffix = matches!(line.as_str(), "st" | "nd" | "rd" | "th");
        let after_digit = joined.ends_with(|c: char| c.is_ascii_digit());
        if !joined.is_empty() && !(is_ordinal_suffix && after_digit) {
            joined.push(' ');
        }
        joined.push_str(line);
    }
    joined
}

fn read_part(
    element: &Element,
    part: &mut Part,
    drums: BTreeMap<String, Option<u8>>,
    from_moment: bool,
) -> Result<(Curves, BTreeMap<usize, Stated>, OverruledKeys), MusicXmlError> {
    let mut reader = PartReader::new(&part.source_id);
    reader.drums = drums;
    reader.directions_from_moment = from_moment;
    for measure in element.children("measure") {
        reader.read_measure(measure)?;
    }
    // No later bar is left to open with a clef pending at the part's end, so
    // it closes the staff's last measure instead.
    for (staff, clef) in std::mem::take(&mut reader.next_clef) {
        if let Some(last) = reader
            .staves
            .get_mut(staff)
            .and_then(|staff| staff.measures.last_mut())
        {
            last.closing_clef = Some(clef);
        }
    }
    part.staves = reader.staves;
    part.transpose = reader.transpose.map(|(_, transpose)| transpose);
    let curves = Curves {
        ends: reader.ends,
        octave_lines: reader.octave_lines,
    };
    Ok((curves, reader.stated, reader.overruled))
}

/// Where something is stated: the bar it stands in, and how far into it.
type Moment = (usize, Beats);

/// What a measure states of the instrument that plays the part from it on.
#[derive(Default)]
struct Stated {
    /// A transposition of nothing says concert pitch; `None` says nothing.
    transpose: Option<(Moment, Transpose)>,
    instrument: Option<(Moment, Instrument)>,
    /// The printed short name, empty where none is printed.
    short: Option<String>,
}

/// Keeps the later in time of what `held` says and what is `said` at `at`: the
/// later in the file of two at one moment. Voices are written one after
/// another, so the order in the file alone does not tell.
fn later<T>(held: &mut Option<(Moment, T)>, at: Moment, said: T) {
    if held.as_ref().is_none_or(|&(before, _)| at >= before) {
        *held = Some((at, said));
    }
}

/// Turns what the measures of the part at `at` state into the changes of
/// instrument of all its staves. A statement of what is in force already
/// makes none.
fn state_switches(score: &mut Score, at: usize, mut stated: BTreeMap<usize, Stated>) {
    // In the first measure it is the part's own.
    if let Some((_, instrument)) = stated.remove(&0).and_then(|first| first.instrument) {
        score.parts[at].instrument = Some(instrument);
    }
    if stated.is_empty() {
        return;
    }
    let playing = score.played_instrument(at);
    let part = &mut score.parts[at];
    let own_short = part
        .abbreviation_display
        .clone()
        .or_else(|| part.abbreviation.clone());
    let mut running = InstrumentSwitch {
        instrument: playing,
        transpose: part.transpose,
        short: None,
    };
    let count = part.measure_count();
    let drums = part
        .staves
        .first()
        .map(Staff::drum_bars)
        .unwrap_or_default();
    let mut switches = Vec::new();
    let mut named = false;
    for (measure, stated) in stated.into_iter().take_while(|&(from, _)| from < count) {
        // A name alone is no change: programs restate it where a system starts.
        if stated.transpose.is_none() && stated.instrument.is_none() {
            continue;
        }
        let transposed = stated
            .transpose
            .map(|(_, to)| to)
            .filter(|&to| Transpose::between(running.transpose, Some(to)).is_some());
        let transpose = transposed.or(running.transpose);
        // Another transposition with no instrument named leaves the part's
        // name to tell which it is.
        // An instrument with no sound name is told by the clef it brings: a
        // transposition stated where the part turns to drums is percussion.
        let turns = drums.get(measure) == Some(&true)
            && measure.checked_sub(1).is_some_and(|before| !drums[before]);
        let named_here = stated
            .instrument
            .map(|(_, instrument)| instrument)
            .or_else(|| (turns && stated.transpose.is_some()).then_some(Instrument::Percussion));
        let instrument = named_here.or_else(|| running.instrument.filter(|_| transposed.is_none()));
        let back = Transpose::between(part.transpose, transpose).is_none()
            && instrument.is_none_or(|instrument| playing == Some(instrument));
        let unchanged = transposed.is_none() && instrument == running.instrument;
        let short = match stated.short {
            // A copy of the part's own name would not follow a rename.
            Some(short) if back && own_short.as_ref() == Some(&short) => None,
            Some(short) => Some(short),
            None if unchanged => running.short.clone(),
            None => None,
        };
        // A way back says exactly what the part's own does, or it would count
        // as one instrument more.
        let next = InstrumentSwitch {
            instrument: if back { playing } else { instrument },
            transpose: if back {
                part.transpose
            } else {
                transpose.filter(|&to| Transpose::between(None, Some(to)).is_some())
            },
            short,
        };
        if next != running {
            named |= named_here.is_some();
            switches.push((measure, next.clone(), back));
            running = next;
        }
    }
    // A way back has to name the part's instrument, and an export names the
    // others only for a part that declares one.
    if named {
        part.instrument = part.instrument.or(playing);
    }
    for (measure, mut switch, back) in switches {
        if back {
            switch.instrument = part.instrument;
        }
        for staff in &mut part.staves {
            if let Some(held) = staff.measures.get_mut(measure) {
                held.attributes.switch = Some(switch.clone());
            }
        }
    }
}

/// A `<clef>` read at a cursor past the measure's start, waiting for the
/// event on its staff that it stands in front of.
struct PendingClef {
    staff: usize,
    /// Position in the measure, in whole notes from its start.
    at: Beats,
    clef: Clef,
}

/// A direction waiting for the event it stands in front of.
///
/// A direction stands in front of the music it marks, so it waits here until
/// the staff it names produces an event to hang it on. Unlike graces or the
/// measure cursor, a direction can outlive its measure: one on a staff that
/// produced no event at all this bar carries into the next one, which is why
/// this lives on the part reader rather than inside `read_measure`. A wedge
/// stop after the staff's last note does not carry: it lands on that note by
/// the end-of-bar rule instead.
struct PendingDirection {
    staff: usize,
    /// Position in the measure, in whole notes from its start: the cursor
    /// where the `<direction>` stood plus its `<offset>`.
    at: Beats,
    direction: Direction,
    /// The part of the direction's shift that came from `relative-x`. A
    /// direction carried into the next bar keeps only this: its `default-x`
    /// named a spot in the bar it was written in.
    relative_shift: i32,
    /// For an end of a hairpin, the start in [`BarState::hairpins`]: itself, or
    /// the one it closes. `None` for a stop whose start is in an earlier bar.
    hairpin: Option<usize>,
}

/// An `<octave-shift>` of the bar being read.
///
/// It names a moment of a staff and no voice. Voices are written one after
/// another, so the chords it applies to, and the other end of its line, may
/// come later in the file: it is resolved once the whole bar is read.
struct OctaveShift {
    staff: usize,
    /// Position in the measure, in whole notes from its start.
    at: Beats,
    event: OctaveShiftEvent,
    /// How many chords of the bar were read before it.
    read: usize,
    /// Whether an `<offset>` moved it back from where it was written.
    moved_back: bool,
    /// Whether the `<direction>` names a `<voice>`.
    voiced: bool,
}

/// An octave line that has started and not yet stopped.
struct OpenOctave {
    /// How many octaves nearer the staff the covered notes are drawn; see
    /// `SpannerKind::OctaveLine`.
    octaves: i8,
    /// Its first chord, once a bar that has one has been read.
    from: Option<Place>,
    /// Where it starts in the bar being read, how many of its chords were
    /// read before it did, and whether an `<offset>` moved it back. All three
    /// matter only while `from` is unknown.
    at: Beats,
    read: usize,
    moved_back: bool,
}

/// A chord of the bar being read.
#[derive(Clone, Copy)]
struct BarChord {
    onset: Beats,
    place: Place,
}

/// The note or rest a following `<chord/>` continues: where it went and when.
#[derive(Clone, Copy)]
struct Placed {
    staff: usize,
    voice: u8,
    onset: Beats,
}

/// Per-`(staff, voice)` events pushed this bar: onset, ticks and event index,
/// in push order.
type Starts = BTreeMap<(usize, u8), Vec<(Beats, Beats, usize)>>;

/// A hairpin's start read this bar. A number can be used again in the same bar,
/// so a stop is matched with its start as they are read.
struct HairpinStart {
    staff: usize,
    number: u8,
    /// The `<voice>` of its `<direction>`, which tells it from one of the same
    /// number open in another voice.
    written: Option<String>,
    /// Not stopped yet.
    open: bool,
    /// The voice of the event it went to, once it has one.
    voice: Option<u8>,
}

/// State scoped to one measure, reset every bar: a chord never spans a
/// barline, and neither does anything that decides where one lands.
#[derive(Default)]
struct BarState {
    cursor: Cursor,
    /// The event with the greatest onset placed so far on each staff this
    /// bar, for the end-of-measure pending-direction rule below.
    latest: BTreeMap<usize, (u8, usize, Beats)>,
    /// Graces wait for the note they ornament, which is the next one of
    /// their own voice. One left waiting at the end of the measure had
    /// nothing to ornament: MusicXML can write graces after a note as well
    /// as before it, and those are not read.
    graces: BTreeMap<(usize, u8), Vec<Grace>>,
    /// A curve ending on a grace note cannot say which event it sits in
    /// until the note that grace ornaments arrives, so it waits with it.
    grace_ends: BTreeMap<(usize, u8), Vec<SpannerEnd>>,
    placed: Option<Placed>,
    /// The hairpins started so far this bar, in the order they were read.
    hairpins: Vec<HairpinStart>,
    /// One entry per event pushed this bar, by the voice it went to: a
    /// crossed head searches this to find a chord already placed at its
    /// onset, on whichever staff and voice it looks at, before falling back
    /// to a voice of its own. Filled only where an event is pushed, never by
    /// `pad` and never by a note that produced nothing.
    starts: Starts,
    /// The chords pushed so far this bar, in the order they were read.
    chords: Vec<BarChord>,
    octave_shifts: Vec<OctaveShift>,
    /// Where each voice's own notes and rests sound this bar, from a
    /// pre-scan run once at the top of `read_measure`. A crossed head must
    /// avoid a voice whose own material overlaps the moment it sounds, past
    /// or future, which `Cursor::ends` alone cannot say.
    own: BTreeMap<(usize, u8), Vec<(Beats, Beats)>>,
    /// How many of `own`'s spans for each `(staff, voice)` the main pass has
    /// already read, in the same non-grace, non-`<chord/>` count `own_spans`
    /// used to record them. A candidate voice's *already-read* own notes are
    /// no risk — they are already pushed, in order — but an *unread* one
    /// that sounds before or under a crossed head would have to be pushed
    /// after it, behind where it actually sounds, since events are only ever
    /// appended.
    consumed: BTreeMap<(usize, u8), usize>,
    /// Notes of this bar whose voice is on another staff than they are
    /// written on, from `crossed_notes` and then `rehome_runs`, run once at
    /// the top of `read_measure`, keyed by the `<note>` ordinal `note_ordinal`
    /// counts. See `staff_of`.
    crossed: BTreeMap<usize, (usize, i8)>,
    /// Where each grace waits this bar, from `grace_places` run once at the
    /// top of `read_measure`, keyed by the same `<note>` ordinal.
    grace_places: BTreeMap<usize, (usize, i8)>,
    /// The ordinal `read_note` will give the next `<note>` child it sees,
    /// counting graces — the same count `crossed_notes` and `own_spans` key
    /// their answers on.
    note_ordinal: usize,
    /// Where this part's notes stand across the bar in the source, from
    /// `source_columns` run once at the top of `read_measure`.
    source: SourceColumns,
}

/// Where a part's notes stand along a bar as the source drew them, to turn a
/// direction's `default-x` into a distance from the spot its moment falls on.
///
/// Otofu spaces notes its own way, so a source x means nothing as a position
/// on the page; only its difference from the source's x for the same moment
/// carries over. That is all this is for, so it reads this part's own notes
/// and not every part's: the engraver places the moment itself over the
/// columns of the whole system.
#[derive(Default)]
struct SourceColumns {
    /// Each onset's smallest `default-x` among its chords' regular heads: a
    /// second voice can stand right of the column the others share. A head
    /// the source moved across the stem to clear a second does not count —
    /// it stands a head's width off the column, and Otofu anchors a direction
    /// on the regular head, so a shift measured from the displaced one would
    /// come out that much too large.
    xs: BTreeMap<Beats, f64>,
    /// The furthest any note or `<forward>` reaches, which is the bar's length
    /// even for a pickup or an unmetered bar, where the time signature does
    /// not say.
    length: Beats,
    /// The measure's `width` in tenths, where the source gives one.
    width: Option<f64>,
}

impl BarState {
    /// Notes the voice a hairpin's start went to.
    fn hairpin_landed(&mut self, entry: &PendingDirection, voice: u8) {
        if let (Some(start), DirectionKind::HairpinStart { .. }) =
            (entry.hairpin, &entry.direction.kind)
        {
            self.hairpins[start].voice = Some(voice);
        }
    }
}

impl BarState {
    /// The index of the last chord of `staff` among the first `read`.
    fn preceding_chord(&self, staff: usize, read: usize) -> Option<usize> {
        self.chords[..read]
            .iter()
            .rposition(|chord| chord.place.staff == staff)
    }

    /// The chord `line` begins on: the earliest of `staff` at or after its
    /// start, in whichever voice. Of several sounding there, the first written
    /// after the direction. A negative offset never reaches the chord written
    /// just before it: Finale moves a start back a little that way, which
    /// would take in a short note ahead of the line.
    fn first_chord(&self, staff: usize, line: &OpenOctave) -> Option<BarChord> {
        let skipped = line
            .moved_back
            .then(|| self.preceding_chord(staff, line.read))
            .flatten();
        self.chords
            .iter()
            .enumerate()
            .filter(|&(index, chord)| {
                chord.place.staff == staff && chord.onset >= line.at && Some(index) != skipped
            })
            .min_by_key(|&(index, chord)| (chord.onset, index < line.read, index))
            .map(|(_, &chord)| chord)
    }

    /// The last chord of `staff` to start, in whichever voice; of several, the
    /// one of the lowest voice.
    fn last_chord(&self, staff: usize) -> Option<Place> {
        self.chords
            .iter()
            .enumerate()
            .filter(|(_, chord)| chord.place.staff == staff)
            .max_by_key(|&(index, chord)| (chord.onset, Reverse(chord.place.voice), Reverse(index)))
            .map(|(_, chord)| chord.place)
    }
}

impl SourceColumns {
    /// Records the column of one chord, as the smallest `default-x` of its
    /// heads that stand on the stem's own side.
    ///
    /// Two heads a second apart cannot share a side of the stem, so the source
    /// moves one across: the upper one with a stem up, the lower one with a
    /// stem down. The head the stem grows from never moves, and each head
    /// beside a settled one is moved in turn. A chord with no stem written
    /// takes the direction the staff position gives, away from whichever
    /// outer head is further from the middle line.
    fn settle(&mut self, chord: Option<(Beats, Vec<&Element>)>, bottoms: &BTreeMap<usize, i32>) {
        let Some((at, notes)) = chord else {
            return;
        };
        let positions: Vec<Option<i32>> = notes
            .iter()
            .map(|note| {
                read_pitched_note(note)
                    .and_then(|note| note.pitch())
                    .map(Pitch::diatonic_position)
            })
            .collect();
        let pitched = || positions.iter().flatten().copied();
        let stem_up = notes
            .iter()
            .find_map(|note| match note.child_text("stem") {
                Some("up") => Some(true),
                Some("down") => Some(false),
                _ => None,
            })
            .unwrap_or_else(|| {
                let staff = staff_index(notes[0].child_text("staff"));
                let bottom = bottoms
                    .get(&staff)
                    .copied()
                    .unwrap_or_else(|| Clef::TREBLE.bottom_line_position());
                // The middle line is four steps above the bottom one.
                let middle = bottom + 4;
                let lowest = pitched().min().unwrap_or(middle);
                let highest = pitched().max().unwrap_or(middle);
                middle - lowest > highest - middle
            });

        let mut order: Vec<usize> = (0..notes.len())
            .filter(|&i| positions[i].is_some())
            .collect();
        order.sort_by_key(|&i| {
            positions[i].map(|position| if stem_up { position } else { -position })
        });
        let mut displaced = vec![false; notes.len()];
        let mut previous: Option<usize> = None;
        for index in order {
            if let (Some(before), Some(here)) = (previous, positions[index])
                && !displaced[before]
                && positions[before].is_some_and(|there| (here - there).abs() == 1)
            {
                displaced[index] = true;
            }
            previous = Some(index);
        }

        let Some(x) = notes
            .iter()
            .zip(&displaced)
            .filter(|&(_, &moved)| !moved)
            .filter_map(|(note, _)| read_tenths(note, "default-x"))
            .reduce(f64::min)
        else {
            return;
        };
        self.xs
            .entry(at)
            .and_modify(|known| *known = known.min(x))
            .or_insert(x);
    }

    /// The source's x at `at`: a note's own, else interpolated between the
    /// notes on either side, running toward the barline past the last one.
    fn x_at(&self, at: Beats) -> Option<f64> {
        if let Some(&x) = self.xs.get(&at) {
            return Some(x);
        }
        let ratio = |part: Beats, whole: Beats| {
            (*part.numer() as f64 / *part.denom() as f64)
                / (*whole.numer() as f64 / *whole.denom() as f64)
        };
        let before = self.xs.range(..at).next_back();
        let after = self.xs.range(at..).next();
        match (before, after) {
            (Some((&t0, &x0)), Some((&t1, &x1))) => Some(x0 + (x1 - x0) * ratio(at - t0, t1 - t0)),
            (Some((&t0, &x0)), None) => match self.width {
                Some(width) if self.length > t0 => {
                    Some(x0 + (width - x0) * ratio(at - t0, self.length - t0).clamp(0.0, 1.0))
                }
                _ => Some(x0),
            },
            (None, Some((_, &x1))) => Some(x1),
            (None, None) => None,
        }
    }
}

/// The per-part state that MusicXML carries implicitly from measure to measure.
struct PartReader<'a> {
    id: &'a str,
    /// See [`declared_drums`].
    drums: BTreeMap<String, Option<u8>>,
    /// The part's own, from the first measure. Ranked by whether it is a
    /// fallback to a `<transpose>` for another staff, then by how far into the
    /// measure it stands.
    transpose: Option<((bool, Beats), Transpose)>,
    /// By the measure each holds from.
    stated: BTreeMap<usize, Stated>,
    overruled: OverruledKeys,
    /// Ticks per quarter note, which a part may redefine at any measure.
    /// MusicXML types this as a decimal, so it is kept as `Beats` rather than
    /// rounded to an integer.
    divisions: Option<Beats>,
    /// The metre in force, which a `<time>` sets and later bars inherit.
    time: Option<TimeSignature>,
    staff_count: usize,
    /// Whether the source hid each staff's notation, per
    /// `<staff-details print-object>`, carried forward from the measure that
    /// sets it until the next marker for that staff.
    hidden: Vec<bool>,
    /// The `<measure-style><slash>` in force on each staff.
    styles: Vec<Option<BarStyle>>,
    /// Those stated after the start of the bar being read, which count from the
    /// next one. The staff is `None` for all of them.
    later_styles: Vec<(Option<usize>, Option<BarStyle>)>,
    staves: Vec<Staff>,
    /// Numbers of the measures already emitted, used to back-fill a staff that
    /// only appears part way through the part.
    numbers: Vec<u32>,
    counter: u32,
    /// Curve ends met so far, waiting for the ids that will let them be paired.
    ends: Vec<SpannerEnd>,
    /// Directions not yet attached to an event, carried across a measure
    /// boundary when the staff they name produced no event at all in the bar.
    pending: Vec<PendingDirection>,
    /// Clefs read past cursor 0 this bar, waiting for an event on their staff.
    pending_clefs: Vec<PendingClef>,
    /// A clef still pending at the end of a bar, to be written into the next
    /// bar's `attributes.clef` before its children are read.
    next_clef: BTreeMap<usize, Clef>,
    /// The octave lines still open, by staff and `<octave-shift>` `number`, the
    /// latest one last.
    open_octaves: BTreeMap<(usize, u8), Vec<OpenOctave>>,
    octave_lines: Vec<OctaveLine>,
    /// The last chord each staff sounded in the bars already read: where a
    /// line ends whose stop has no chord of its own bar before it.
    last_chord: BTreeMap<usize, Place>,
    /// Whether a direction's `default-x` counts from its own moment instead of
    /// from the start of the measure (see `read_shift`).
    directions_from_moment: bool,
}

impl<'a> PartReader<'a> {
    fn new(id: &'a str) -> Self {
        Self {
            id,
            drums: BTreeMap::new(),
            transpose: None,
            stated: BTreeMap::new(),
            overruled: OverruledKeys::new(),
            divisions: None,
            time: None,
            staff_count: 1,
            hidden: Vec::new(),
            styles: Vec::new(),
            later_styles: Vec::new(),
            staves: Vec::new(),
            numbers: Vec::new(),
            counter: 0,
            ends: Vec::new(),
            pending: Vec::new(),
            pending_clefs: Vec::new(),
            next_clef: BTreeMap::new(),
            open_octaves: BTreeMap::new(),
            octave_lines: Vec::new(),
            last_chord: BTreeMap::new(),
            directions_from_moment: false,
        }
    }

    /// [`read_note`], with the drum an unpitched note's instrument sounds as. A
    /// part with one instrument need not name it on its notes.
    fn sounded_note(&self, element: &Element) -> Option<Note> {
        let mut note = read_note(element)?;
        if let NotePlacement::Unpitched { sound, .. } = &mut note.placement {
            let named = element
                .child("instrument")
                .and_then(|instrument| instrument.attribute("id"));
            *sound = match named {
                Some(id) => self.drums.get(id).copied().flatten(),
                None if self.drums.len() == 1 => self.drums.values().copied().next().flatten(),
                None => None,
            };
        }
        Some(note)
    }

    fn read_measure(&mut self, element: &Element) -> Result<(), MusicXmlError> {
        let number = self.next_number(element.attribute("number"));
        let mut measures = Vec::new();
        ensure_staves(&mut measures, self.staff_count);
        // A clef left pending at the previous bar's end opens this one, unless
        // an explicit `<clef>` at cursor 0 below overwrites it.
        for (staff, clef) in std::mem::take(&mut self.next_clef) {
            ensure_staves(&mut measures, staff + 1);
            measures[staff].attributes.clef = Some(clef);
        }

        let mut crossed = crossed_notes(element);
        self.rehome_runs(element, &mut crossed);
        let mut bar = BarState {
            own: self.own_spans(element, &crossed),
            grace_places: grace_places(element, &crossed),
            source: self.source_columns(element),
            crossed,
            ..BarState::default()
        };
        // A page break outranks a system break where a `<print>` states
        // both, and several `<print>` elements in one bar (rare, but legal)
        // only strengthen what is already found: a page break already seen
        // this bar is never downgraded back to a system break.
        let mut system_break = None;
        for child in &element.children {
            match child.name.as_str() {
                "print" => {
                    if child.attribute("new-page") == Some("yes") {
                        system_break = Some(Break::Page);
                    } else if child.attribute("new-system") == Some("yes") && system_break.is_none()
                    {
                        system_break = Some(Break::System);
                    }
                    if let Some(display) = child.child("part-abbreviation-display") {
                        let short = match display.attribute("print-object") {
                            Some("no") => None,
                            _ => read_display(child, "part-abbreviation-display"),
                        };
                        let measure = self.numbers.len();
                        self.stated.entry(measure).or_default().short =
                            Some(short.unwrap_or_default());
                    }
                }
                "attributes" => self.read_attributes(child, &mut measures, bar.cursor.at)?,
                "sound" => {
                    let at = bar.cursor.at + self.read_offset(child);
                    self.read_instrument_change(child, at);
                }
                "direction" => {
                    if let Some(sound) = child.child("sound") {
                        // The sound's own offset, else the direction's where
                        // that one is said to move the sound too.
                        let moved = |offset: &Element| offset.attribute("sound") == Some("yes");
                        let offset = if sound.child("offset").is_some() {
                            self.read_offset(sound)
                        } else if child.child("offset").is_some_and(moved) {
                            self.read_offset(child)
                        } else {
                            Beats::from_integer(0)
                        };
                        self.read_instrument_change(sound, bar.cursor.at + offset);
                    }
                    let staff = staff_index(child.child_text("staff"));
                    let octave_shifts = read_octave_shifts(child);
                    let offset = self.read_offset(child);
                    let mut at = bar.cursor.at + offset;
                    if at < Beats::from_integer(0) {
                        at = bar.cursor.at;
                    }
                    let source_x = if self.directions_from_moment {
                        Some(0.0)
                    } else {
                        bar.source.x_at(at)
                    };
                    let directions = read_directions(child, source_x);
                    if !directions.is_empty() || !octave_shifts.is_empty() {
                        // An octave line clamps at zero rather than falling back
                        // to the cursor: a negative offset still reaches as far
                        // back as it can, instead of losing the offset entirely.
                        let octave_at = (bar.cursor.at + offset).max(Beats::from_integer(0));
                        for event in octave_shifts {
                            bar.octave_shifts.push(OctaveShift {
                                staff,
                                at: octave_at,
                                event,
                                read: bar.chords.len(),
                                moved_back: offset < Beats::from_integer(0),
                                voiced: child.child("voice").is_some(),
                            });
                        }
                        let written = child.child_text("voice");
                        for (direction, relative_shift) in directions {
                            let hairpin = match direction.kind {
                                DirectionKind::HairpinStart { number, .. } => {
                                    bar.hairpins.push(HairpinStart {
                                        staff,
                                        number,
                                        written: written.map(str::to_owned),
                                        open: true,
                                        voice: None,
                                    });
                                    Some(bar.hairpins.len() - 1)
                                }
                                DirectionKind::HairpinStop { number } => {
                                    let closed = bar.hairpins.iter().rposition(|start| {
                                        start.open
                                            && (start.staff, start.number) == (staff, number)
                                            && match (start.written.as_deref(), written) {
                                                (Some(start), Some(stop)) => start == stop,
                                                _ => true,
                                            }
                                    });
                                    if let Some(closed) = closed {
                                        bar.hairpins[closed].open = false;
                                    }
                                    closed
                                }
                                _ => None,
                            };
                            self.pending.push(PendingDirection {
                                staff,
                                at,
                                direction,
                                relative_shift,
                                hairpin,
                            });
                        }
                    }
                }
                // `<harmony>` is a measure child in its own right, not one of
                // `<direction>`'s `<direction-type>`s, but a chord name waits
                // for its event exactly as a direction does.
                "harmony" => {
                    if child.attribute("print-object") != Some("no")
                        && let Some(harmony) = read_harmony(child)
                    {
                        let staff = staff_index(child.child_text("staff"));
                        let placement = match child.attribute("placement") {
                            Some("above") => Some(Placement::Above),
                            Some("below") => Some(Placement::Below),
                            _ => None,
                        };
                        let offset = self.read_offset(child);
                        let mut at = bar.cursor.at + offset;
                        if at < Beats::from_integer(0) {
                            at = bar.cursor.at;
                        }
                        self.pending.push(PendingDirection {
                            staff,
                            at,
                            direction: Direction {
                                kind: DirectionKind::Harmony(harmony),
                                placement,
                                source_height: None,
                                offset: Beats::from_integer(0),
                                shift: 0,
                                align: None,
                            },
                            relative_shift: 0,
                            hairpin: None,
                        });
                    }
                }
                "note" => self.read_note(child, &mut measures, &mut bar)?,
                "backup" | "forward" => {
                    if let Some(ticks) = self.read_ticks(child)? {
                        bar.cursor.moved_by(if child.name == "backup" {
                            -ticks
                        } else {
                            ticks
                        });
                    }
                }
                "barline" => read_barline(child, &mut measures),
                _ => {}
            }
        }

        // What is left either lands on the last event of its staff — the one
        // with the greatest onset, not the last one pushed, since a voice
        // after a `<backup>` can sit earlier than the voice before it — or,
        // the staff having produced nothing this bar, waits at that staff's
        // start for the next one.
        let time = self
            .time
            .clone()
            .unwrap_or_else(|| TimeSignature::new(4, 4));
        let carried = std::mem::take(&mut self.pending);
        self.pending = carried
            .into_iter()
            .filter_map(|mut entry| match bar.latest.get(&entry.staff) {
                Some(&(latest_voice, latest_event, _)) => {
                    // An event of the staff that starts at the direction's
                    // moment is a better home than the latest one: a
                    // direction written after a later voice's last note
                    // stands where the cursor was, not at the staff's end.
                    let mut home = event_starting_at(&bar, entry.staff, entry.at, None)
                        .unwrap_or((latest_voice, latest_event));
                    // Hairpins pair in reading order, so a stop put in a voice
                    // before its start's would leave both ends alone.
                    if matches!(entry.direction.kind, DirectionKind::HairpinStop { .. })
                        && let Some(voice) =
                            entry.hairpin.and_then(|start| bar.hairpins[start].voice)
                        && voice > home.0
                        && let Some(&(_, _, last)) = bar
                            .starts
                            .get(&(entry.staff, voice))
                            .and_then(|starts| starts.last())
                    {
                        home = (voice, last);
                    }
                    let (voice, event) = home;
                    bar.hairpin_landed(&entry, voice);
                    if let Some(events) = measures
                        .get_mut(entry.staff)
                        .and_then(|measure| {
                            measure
                                .voices
                                .iter_mut()
                                .find(|voice_ref| voice_ref.number == voice)
                        })
                        .map(|voice_ref| &mut voice_ref.events)
                        && event < events.len()
                    {
                        let onset = model_onset(&events[..event], &time);
                        land(&mut entry.direction, entry.at, onset);
                        event_directions_mut(&mut events[event]).push(entry.direction);
                    }
                    None
                }
                None => {
                    entry.at = Beats::from_integer(0);
                    entry.direction.shift = entry.relative_shift;
                    // The list it points into ends with the bar.
                    entry.hairpin = None;
                    Some(entry)
                }
            })
            .collect();
        for staff_measure in &mut measures {
            reland_drifted_directions(staff_measure, &time);
            merge_spelled_dynamics(staff_measure, &time, &bar.source);
        }

        // A clef nothing followed this bar opens the next one instead, since
        // there is no event left to print it in front of. Inserting in read
        // order means the last one a staff saw is what stands, matching
        // `take_pending_clef`'s own rule.
        self.next_clef = std::mem::take(&mut self.pending_clefs)
            .into_iter()
            .map(|entry| (entry.staff, entry.clef))
            .collect();

        self.place_octave_lines(&mut bar);

        let measure = self.numbers.len();
        let staves_with_chords: BTreeSet<usize> =
            bar.chords.iter().map(|chord| chord.place.staff).collect();
        for staff in staves_with_chords {
            if let Some(place) = bar.last_chord(staff) {
                self.last_chord.insert(staff, place);
            }
        }

        // The score's first measure never carries a break: a system starts
        // on it regardless of what the source wrote there.
        if measure == 0 {
            system_break = None;
        }
        self.push_measure(number, measures, system_break);
        Ok(())
    }

    /// The number to print above the measure.
    ///
    /// MusicXML allows non-numeric numbers such as `X1` for inserted measures,
    /// in which case a running counter continues from the previous measure.
    fn next_number(&mut self, attribute: Option<&str>) -> u32 {
        self.counter = attribute
            .and_then(|text| text.parse::<u32>().ok())
            .unwrap_or(self.counter + 1);
        self.counter
    }

    /// The measure what is stated at `at` in the bar being read holds from: a
    /// change of instrument starts at a barline.
    fn holds_from(&self, at: Beats) -> usize {
        self.numbers.len() + usize::from(at > Beats::from_integer(0))
    }

    /// Notes the instrument a `<sound>` changes to, where MusicXML's list of
    /// sounds names one Otofu knows. In a part that declares several
    /// instruments it changes one of them, not what plays the part.
    fn read_instrument_change(&mut self, sound: &Element, at: Beats) {
        // A drum is a sound of the part rather than an instrument of its own.
        if self.drums.values().filter(|key| key.is_none()).count() > 1 {
            return;
        }
        let mut named = sound.children("instrument-change").map(|change| {
            change
                .child_text("instrument-sound")
                .and_then(instrument_by_sound)
        });
        if let Some(Some(instrument)) = named.next()
            && named.all(|other| other == Some(instrument))
        {
            let measure = self.holds_from(at);
            let moment = (self.numbers.len(), at);
            let held = &mut self.stated.entry(measure).or_default().instrument;
            later(held, moment, instrument);
        }
    }

    fn read_attributes(
        &mut self,
        element: &Element,
        measures: &mut Vec<StaffMeasure>,
        at: Beats,
    ) -> Result<(), MusicXmlError> {
        if let Some(text) = element.child_text("divisions") {
            let divisions = parse_decimal(text).ok_or_else(|| invalid_value("divisions", text))?;
            if divisions <= Beats::from_integer(0) {
                return Err(invalid_value("divisions", text));
            }
            self.divisions = Some(divisions);
        }
        if let Some(count) = element
            .child_text("staves")
            .and_then(|text| text.parse::<usize>().ok())
        {
            self.staff_count = self.staff_count.max(count.max(1));
        }
        ensure_staves(measures, self.staff_count);

        // Finale's "Optimize" writes this as a per-measure marker on the
        // system's first bar; the state it sets applies from here onward
        // until the next marker for the same staff. `push_measure` stamps it
        // onto every measure of the stretch, not just the one carrying the
        // marker, once the bar's staves are all known.
        for details in element.children("staff-details") {
            let hide = match details.attribute("print-object") {
                Some("no") => true,
                Some("yes") => false,
                // No `print-object` (staff lines, tuning) or an unrecognised
                // value changes nothing.
                _ => continue,
            };
            match details.attribute("number") {
                Some(text) => {
                    let staff = staff_index(Some(text));
                    self.ensure_hidden(staff + 1);
                    self.hidden[staff] = hide;
                }
                None => {
                    self.ensure_hidden(self.staff_count);
                    self.hidden.iter_mut().for_each(|entry| *entry = hide);
                }
            }
        }

        // The model reads a part from its first staff, so a transposition for
        // another staff alone is left out, unless the first measure has no
        // other: then it is the whole part's.
        let transpose = element
            .children("transpose")
            .find(|transpose| matches!(transpose.attribute("number"), None | Some("1")));
        if self.numbers.is_empty()
            && let Some(own) = transpose.or_else(|| element.child("transpose"))
        {
            let rank = (transpose.is_none(), at);
            if self.transpose.is_none_or(|(held, _)| rank < held) {
                self.transpose = Some((rank, read_transpose(own)));
            }
        }
        let measure = self.holds_from(at);
        if measure > 0
            && let Some(transpose) = transpose
        {
            let moment = (self.numbers.len(), at);
            let held = &mut self.stated.entry(measure).or_default().transpose;
            later(held, moment, read_transpose(transpose));
        }
        // A `<key>` or `<time>` with a `number` is that staff's own, which is
        // how a signature hidden on some staves only is written; without one
        // it answers for every staff of the part.
        for declaration in element.children("key") {
            let Some((key, overruled)) = read_key(declaration) else {
                continue;
            };
            let hidden = declaration.attribute("print-object") == Some("no");
            for measure in staves_named(measures, declaration.attribute("number")) {
                measure.attributes.key = Some(key.clone());
                measure.overruled.clone_from(&overruled);
                measure.attributes.key_hidden = hidden;
            }
        }
        for declaration in element.children("time") {
            let Some(time) = read_time(declaration) else {
                continue;
            };
            let hidden = declaration.attribute("print-object") == Some("no");
            for measure in staves_named(measures, declaration.attribute("number")) {
                measure.attributes.time = Some(time.clone());
                measure.attributes.time_hidden = hidden;
            }
            self.time = Some(time);
        }
        // A measure style is written per staff where the source says which, and
        // for the part where it does not — but a rest lasting twenty measures
        // is a fact about the part, so a declaration on any staff answers for
        // all of them.
        if let Some(measures_rested) = element
            .children("measure-style")
            .filter_map(|style| style.child_text("multiple-rest"))
            .filter_map(|text| text.trim().parse::<u32>().ok())
            .find(|count| *count > 0)
        {
            for measure in measures.iter_mut() {
                measure.multiple_rest = Some(measures_rested);
            }
        }
        // A bar may stop one style and start another, so every one is taken.
        for declaration in element.children("measure-style") {
            let staff = declaration
                .attribute("number")
                .map(|number| staff_index(Some(number)));
            for slash in declaration.children("slash") {
                let style = match slash.attribute("type") {
                    Some("start") if slash.attribute("use-stems") == Some("yes") => {
                        Some(BarStyle::Rhythm)
                    }
                    Some("start") => Some(BarStyle::Slashes),
                    Some("stop") => None,
                    _ => continue,
                };
                if at == Beats::from_integer(0) {
                    self.set_style(staff, style);
                } else {
                    self.later_styles.push((staff, style));
                }
            }
        }
        for declaration in element.children("clef") {
            let staff = staff_index(declaration.attribute("number"));
            ensure_staves(measures, staff + 1);
            if let Some(clef) = read_clef(declaration) {
                // A staff with no clef in force yet has nothing before this one
                // to be read in, so it is the staff's opening clef wherever the
                // exporter happened to write it.
                if at == Beats::from_integer(0) || !self.has_clef(staff, measures) {
                    measures[staff].attributes.clef = Some(clef);
                } else {
                    self.pending_clefs.push(PendingClef { staff, at, clef });
                }
            }
        }
        Ok(())
    }

    /// Where each voice's own notes and rests sound this bar — every `<note>`
    /// except graces and `<chord/>` continuations — as `[onset, end)` spans.
    ///
    /// Run once before the main pass, so that a crossed head can tell whether
    /// a voice's own material will occupy the moment it sounds even where
    /// that material has not been read yet — the read order of the staves
    /// says nothing about which one the source meant to come "first". Divisions
    /// are tracked locally rather than through `self`, and never advance it:
    /// this walk must not have side effects on the state the main pass reads.
    ///
    /// Accepted divergence from the main pass: a `<chord/>` note that ends up
    /// going through `Cursor::take` rather than being placed by onset — a
    /// `<chord/>` rest, one this reader does not recognise, one with no
    /// `placed` to continue, or a same-voice one whose base turned out to be
    /// a rest — is not counted here, because it carries no `<chord/>`-free
    /// duration of its own to record a span for. The main pass still reads
    /// it correctly; only this pre-scan's picture of it differs.
    ///
    /// Keyed on `staff_of(crossed, ..)` rather than the note's written
    /// `<staff>`, so that a voice's "own" material is judged against the
    /// staff a crossed head's placement rule actually reads it on.
    fn own_spans(
        &self,
        element: &Element,
        crossed: &BTreeMap<usize, (usize, i8)>,
    ) -> BTreeMap<(usize, u8), Vec<(Beats, Beats)>> {
        let mut spans: BTreeMap<(usize, u8), Vec<(Beats, Beats)>> = BTreeMap::new();
        let mut at = Beats::from_integer(0);
        let mut divisions = self.divisions;
        let mut ordinal = 0usize;
        for child in &element.children {
            match child.name.as_str() {
                "attributes" => {
                    if let Some(read) = child
                        .child_text("divisions")
                        .and_then(parse_decimal)
                        .filter(|&value| value > Beats::from_integer(0))
                    {
                        divisions = Some(read);
                    }
                }
                "backup" | "forward" => {
                    let ticks = duration_in_whole_notes(child, divisions);
                    let delta = if child.name == "backup" {
                        -ticks
                    } else {
                        ticks
                    };
                    at = (at + delta).max(Beats::from_integer(0));
                }
                "note" => {
                    // Every `<note>` child advances the ordinal, matching
                    // `read_note`, even where it is skipped below.
                    let this_ordinal = ordinal;
                    ordinal += 1;
                    if child.child("grace").is_some() || child.child("chord").is_some() {
                        continue;
                    }
                    let (staff, _) = staff_of(crossed, this_ordinal, child);
                    let voice = voice_number(child.child_text("voice"));
                    let ticks = duration_in_whole_notes(child, divisions);
                    spans
                        .entry((staff, voice))
                        .or_default()
                        .push((at, at + ticks));
                    at += ticks;
                }
                _ => {}
            }
        }
        spans
    }

    /// Finds a home staff for the voices that cross staves where no written
    /// beam says so, or says it wrongly.
    ///
    /// Voices on different staves can share a number, and a note names only the
    /// staff it is drawn on. So a voice number needs this where `crossed` as it
    /// stands would start a note before the end of an earlier one on the same
    /// staff and number: events are only appended, and it would land late. Its
    /// runs, the notes between two `<backup>`s, are then each a voice of its
    /// own staff. They take staves from the top down in the order written, as
    /// `write_score` writes them; where staves are left over, each run takes
    /// the one most of its notes name, the upper on a tie. A voice with more
    /// runs than the part has staves is left as it is.
    fn rehome_runs(&self, element: &Element, crossed: &mut BTreeMap<usize, (usize, i8)>) {
        let mut at = Beats::from_integer(0);
        let mut divisions = self.divisions;
        let mut staves = self.staff_count;
        let mut ordinal = 0usize;
        let mut backups = 0usize;
        // Each voice number's runs, by the `<backup>`s before them, as
        // (ordinal, written staff).
        let mut runs: BTreeMap<u8, BTreeMap<usize, Vec<(usize, usize)>>> = BTreeMap::new();
        // Each `<chord/>` head's ordinal and its base's.
        let mut heads: Vec<(usize, usize)> = Vec::new();
        let mut last_base: BTreeMap<u8, usize> = BTreeMap::new();
        let mut ends: BTreeMap<(usize, u8), Beats> = BTreeMap::new();
        let mut late: BTreeSet<u8> = BTreeSet::new();
        for child in &element.children {
            match child.name.as_str() {
                "attributes" => {
                    if let Some(read) = child
                        .child_text("divisions")
                        .and_then(parse_decimal)
                        .filter(|&value| value > Beats::from_integer(0))
                    {
                        divisions = Some(read);
                    }
                    if let Some(count) = child.child_text("staves").and_then(|t| t.parse().ok()) {
                        staves = staves.max(count);
                    }
                }
                "backup" | "forward" => {
                    let ticks = duration_in_whole_notes(child, divisions);
                    if child.name == "backup" {
                        backups += 1;
                        at = (at - ticks).max(Beats::from_integer(0));
                    } else {
                        at += ticks;
                    }
                }
                "note" => {
                    let this_ordinal = ordinal;
                    ordinal += 1;
                    if child.child("grace").is_some() {
                        continue;
                    }
                    let voice = voice_number(child.child_text("voice"));
                    if child.child("chord").is_some() {
                        if let Some(&base) = last_base.get(&voice) {
                            heads.push((this_ordinal, base));
                        }
                        continue;
                    }
                    last_base.insert(voice, this_ordinal);
                    let written = staff_index(child.child_text("staff"));
                    staves = staves.max(written + 1);
                    runs.entry(voice)
                        .or_default()
                        .entry(backups)
                        .or_default()
                        .push((this_ordinal, written));
                    let (staff, _) = staff_of(crossed, this_ordinal, child);
                    let end = ends.entry((staff, voice)).or_default();
                    if at < *end {
                        late.insert(voice);
                    }
                    at += duration_in_whole_notes(child, divisions);
                    *end = at;
                }
                _ => {}
            }
        }
        for voice in late {
            let runs = &runs[&voice];
            if runs.len() > staves {
                continue;
            }
            let mut from = 0;
            for (index, notes) in runs.values().enumerate() {
                // The runs after this one need a staff each below it.
                let last = staves - (runs.len() - index);
                let home = (from..=last)
                    .max_by_key(|&staff| {
                        let named = notes.iter().filter(|(_, written)| *written == staff);
                        (named.count(), Reverse(staff))
                    })
                    .unwrap_or(from);
                from = home + 1;
                for &(ordinal, written) in notes {
                    if written == home {
                        crossed.remove(&ordinal);
                    } else {
                        crossed.insert(ordinal, (home, written as i8 - home as i8));
                    }
                }
                // A head follows a base that crosses, as under a beam.
                for &(head, base) in &heads {
                    if notes.iter().any(|&(ordinal, _)| ordinal == base) {
                        match crossed.get(&base).copied() {
                            Some(mapped) => crossed.insert(head, mapped),
                            None => crossed.remove(&head),
                        };
                    }
                }
            }
        }
    }

    /// Where this part's notes stand across the bar in the source: the same
    /// walk as `own_spans`, so that a note's onset here is the one the main
    /// pass gives it.
    fn source_columns(&self, element: &Element) -> SourceColumns {
        let mut columns = SourceColumns {
            width: read_tenths(element, "width"),
            ..SourceColumns::default()
        };
        // Where each staff's bottom line stands under the clef in force, which
        // tells the stem direction of a chord the source gave no stem.
        let mut bottoms: BTreeMap<usize, i32> = self
            .staves
            .iter()
            .enumerate()
            .filter_map(|(staff, earlier)| {
                let clef = earlier
                    .measures
                    .iter()
                    .rev()
                    .find_map(|measure| measure.attributes.clef)?;
                Some((staff, clef.bottom_line_position()))
            })
            .collect();
        for (&staff, clef) in &self.next_clef {
            bottoms.insert(staff, clef.bottom_line_position());
        }
        let mut at = Beats::from_integer(0);
        let mut divisions = self.divisions;
        // The chord being read: a `<chord/>` member only shows up after the
        // note that opens it, so it is settled once the next one starts.
        let mut chord: Option<(Beats, Vec<&Element>)> = None;
        for child in &element.children {
            match child.name.as_str() {
                "attributes" => {
                    if let Some(read) = child
                        .child_text("divisions")
                        .and_then(parse_decimal)
                        .filter(|&value| value > Beats::from_integer(0))
                    {
                        divisions = Some(read);
                    }
                    for declaration in child.children("clef") {
                        if let Some(clef) = read_clef(declaration) {
                            let staff = staff_index(declaration.attribute("number"));
                            bottoms.insert(staff, clef.bottom_line_position());
                        }
                    }
                }
                "backup" | "forward" => {
                    columns.settle(chord.take(), &bottoms);
                    let ticks = duration_in_whole_notes(child, divisions);
                    if child.name == "backup" {
                        at = (at - ticks).max(Beats::from_integer(0));
                    } else {
                        at += ticks;
                        columns.length = columns.length.max(at);
                    }
                }
                "note" => {
                    if child.child("grace").is_some() {
                        continue;
                    }
                    if child.child("chord").is_some() {
                        if let Some((_, notes)) = chord.as_mut() {
                            notes.push(child);
                        }
                        continue;
                    }
                    columns.settle(chord.take(), &bottoms);
                    chord = Some((at, vec![child]));
                    at += duration_in_whole_notes(child, divisions);
                    columns.length = columns.length.max(at);
                }
                _ => {}
            }
        }
        columns.settle(chord.take(), &bottoms);
        columns
    }

    fn read_note(
        &mut self,
        element: &Element,
        measures: &mut Vec<StaffMeasure>,
        bar: &mut BarState,
    ) -> Result<(), MusicXmlError> {
        // Every `<note>` child counts, graces included, so that this ordinal
        // lines up with the one `crossed_notes` and `own_spans` keyed on.
        let ordinal = bar.note_ordinal;
        bar.note_ordinal += 1;
        // `staff` is the staff whose voice this note is read into — its home
        // staff if its voice crosses onto another one, its own
        // otherwise — which is also the staff a pending clef or direction on
        // it is taken from: the clef stands in front of the event in that
        // staff's voice, even though the notehead itself is drawn on the
        // other staff.
        let (staff, shift) = staff_of(&bar.crossed, ordinal, element);
        ensure_staves(measures, staff + 1);
        let voice = voice_number(element.child_text("voice"));
        // The measure being read is the one after every measure already
        // emitted, which is where its curve ends will be looked for.
        let measure = self.numbers.len();

        // A grace note has no written length, so it cannot take a place in a
        // voice whose events are addressed by duration. It waits here for the
        // note it ornaments instead, which folds it in.
        if let Some(grace) = element.child("grace") {
            if let Some(note) = self.sounded_note(element) {
                let (staff, staff_shift) = bar
                    .grace_places
                    .get(&ordinal)
                    .copied()
                    .unwrap_or((staff, 0));
                let waiting = bar.graces.entry((staff, voice)).or_default();
                let chord_note = element.child("chord").is_some();
                let last = waiting.len().saturating_sub(1);
                let within = match waiting.last_mut().filter(|_| chord_note) {
                    // A `<chord/>` on a grace adds to the one before it.
                    Some(previous) => {
                        previous.notes.push(note.clone());
                        (last, previous.notes.len() - 1)
                    }
                    None => {
                        waiting.push(Grace {
                            id: Id::UNASSIGNED,
                            notes: vec![note.clone()],
                            value: element
                                .child_text("type")
                                .and_then(NoteValue::parse)
                                .unwrap_or(NoteValue::Eighth),
                            slash: grace.attribute("slash") == Some("yes"),
                            staff_shift,
                        });
                        (waiting.len() - 1, 0)
                    }
                };
                // `event` is filled in below, once the note this ornaments has
                // taken its place in the voice.
                let at = Place {
                    measure,
                    staff,
                    voice,
                    event: 0,
                    grace: Some(within.0),
                    note: Some(within.1),
                };
                let ends = bar.grace_ends.entry((staff, voice)).or_default();
                ends.extend(tie_end(element, &note, at));
                ends.extend(read_glissandi(element, at));
            }
            return Ok(());
        }
        let ticks = self.read_ticks(element)?;
        let rest = element.child("rest");
        let sounded = match rest {
            Some(_) => None,
            None => self.sounded_note(element),
        };
        let is_chord_continuation = element.child("chord").is_some();

        // Every non-grace note this bar counts against its own `(staff,
        // voice)`, chord continuations aside — the same criterion
        // `own_spans` used to record it, which a crossed head's placement
        // rule needs to tell an unread future span from one already pushed.
        if !is_chord_continuation {
            *bar.consumed.entry((staff, voice)).or_default() += 1;
        }

        // A chord note continues the event before it instead of starting one.
        let chord_note = sounded.as_ref().filter(|_| is_chord_continuation);
        if let (Some(note), Some(placed)) = (chord_note, bar.placed) {
            if (staff, voice) == (placed.staff, placed.voice) {
                // The head continues the note or chord its own staff and
                // voice most recently placed — nothing has been pushed there
                // since, so that is always the last event.
                let target = measures[staff].voice_mut(voice);
                let event = target.events.len().saturating_sub(1);
                if let Some(Event::Chord(chord)) = target.events.last_mut() {
                    chord.notes.push(note.clone());
                    // Beaming belongs to the chord as a whole, and an
                    // exporter may write it on any of its notes.
                    if chord.beams.is_empty() {
                        chord.beams = read_beams(element);
                    }
                    // The first head in document order to carry a fermata
                    // decides the chord's; a head with none leaves it to a
                    // later one.
                    if chord.fermata.is_none() {
                        chord.fermata = read_fermata(element);
                    }
                    // Same rule for the roll: whichever head, arpeggiate or
                    // non-arpeggiate, comes first decides it.
                    if chord.arpeggio.is_none() {
                        chord.arpeggio = read_arpeggio(element);
                    }
                    // Same rule for the tremolo.
                    if chord.tremolo.is_none() {
                        chord.tremolo = read_tremolo(element);
                    }
                    // Same rule for the ornament.
                    if chord.ornament.is_none() {
                        chord.ornament = read_ornament(element);
                    }
                    // A pair boundary draws no bracket, wherever its head
                    // lands.
                    if is_tremolo_pair_boundary(element) {
                        chord.tuplet_start = false;
                        chord.tuplet_stop = false;
                    }
                    let at = Place {
                        measure,
                        staff,
                        voice,
                        event,
                        grace: None,
                        note: Some(chord.notes.len() - 1),
                    };
                    let first_end = self.ends.len();
                    self.ends.extend(tie_end(element, note, at));
                    self.ends.extend(read_glissandi(element, at));
                    stamp(&mut self.ends[first_end..], placed.onset);
                    return Ok(());
                }
                // Nothing there to join (a rest) — falls through to the
                // cursor-driven path below.
            } else {
                // The head crosses to another staff, or to another voice of
                // its own staff: it must land at the base chord's onset
                // rather than wherever this staff's own cursor stands, and it
                // must never move that cursor.
                let ticks = ticks.unwrap_or_default();
                let span = (placed.onset, placed.onset + ticks);
                let own_voice = voice;
                let candidates = std::iter::once(own_voice)
                    .chain((1..=u8::MAX).filter(move |&number| number != own_voice));
                for candidate in candidates {
                    let key = (staff, candidate);
                    let joins = bar.starts.get(&key).and_then(|starts| {
                        starts
                            .iter()
                            .rev()
                            .find(|&&(onset, at_ticks, _)| {
                                onset == placed.onset && at_ticks == ticks
                            })
                            .map(|&(_, _, event)| event)
                    });
                    if let Some(event_index) = joins {
                        let target = measures[staff].voice_mut(candidate);
                        if let Some(Event::Chord(chord)) = target.events.get_mut(event_index) {
                            chord.notes.push(note.clone());
                            if chord.beams.is_empty() {
                                chord.beams = read_beams(element);
                            }
                            // A head that crosses into another chord brings
                            // its fermata to that chord, not the one it was
                            // written with.
                            if chord.fermata.is_none() {
                                chord.fermata = read_fermata(element);
                            }
                            if chord.arpeggio.is_none() {
                                chord.arpeggio = read_arpeggio(element);
                            }
                            if chord.tremolo.is_none() {
                                chord.tremolo = read_tremolo(element);
                            }
                            if chord.ornament.is_none() {
                                chord.ornament = read_ornament(element);
                            }
                            if is_tremolo_pair_boundary(element) {
                                chord.tuplet_start = false;
                                chord.tuplet_stop = false;
                            }
                            let at = Place {
                                measure,
                                staff,
                                voice: candidate,
                                event: event_index,
                                grace: None,
                                note: Some(chord.notes.len() - 1),
                            };
                            let first_end = self.ends.len();
                            self.ends.extend(tie_end(element, note, at));
                            self.ends.extend(read_glissandi(element, at));
                            stamp(&mut self.ends[first_end..], placed.onset);
                            return Ok(());
                        }
                        // A rest at that onset does not qualify — try placing
                        // this candidate instead, below.
                    }
                    let clear = bar.cursor.ends.get(&key).copied().unwrap_or_default() <= span.0;
                    // A span already read is already pushed, in order, and no
                    // risk; an unread one must start at or after this head's
                    // end, or it would have to be pushed behind where it
                    // actually sounds once the main pass finally reads it.
                    let consumed = bar.consumed.get(&key).copied().unwrap_or(0);
                    let overlaps_unread = bar.own.get(&key).is_some_and(|spans| {
                        spans[consumed.min(spans.len())..].iter().any(|&(a, _)| {
                            if ticks == Beats::from_integer(0) {
                                a <= span.0
                            } else {
                                a < span.1
                            }
                        })
                    });
                    if clear && !overlaps_unread {
                        let gap = bar.cursor.place(staff, candidate, span.0, ticks);
                        self.push_chord(
                            measures,
                            bar,
                            element,
                            note,
                            staff,
                            candidate,
                            voice,
                            span.0,
                            Some(ticks),
                            gap,
                            shift,
                        )?;
                        return Ok(());
                    }
                }
                // Unreachable in practice: a voice number the bar never used
                // has no spans and no recorded end, so the search above
                // always terminates at or before it.
                return Ok(());
            }
        }

        // The onset has to be read before `cursor.take` moves the cursor past
        // it, both to decide which pending directions this event is early
        // enough to take and to record it in `bar.latest` below.
        let onset = bar.cursor.at;
        let gap = bar.cursor.take(staff, voice, ticks);

        // A note that is neither a rest nor anything this reader recognises —
        // a figured bass line, say — still moves the cursor, but produces no
        // event; its staff's pending directions must keep waiting for one
        // that does, rather than being taken and dropped here. It also has no
        // moment of its own for a later `<chord/>` to join.
        if rest.is_none() && sounded.is_none() {
            bar.placed = None;
            return Ok(());
        }

        match rest {
            Some(rest) => {
                // A rest never joins a chord, so it is built and pushed here
                // rather than through `push_chord`, which only ever creates
                // `Event::Chord`.
                let directions = self.take_pending(measures, bar, staff, voice, onset);
                let landed = directions.len();
                let clef_change = self.take_pending_clef(staff, onset);
                let duration = self.read_duration(element, ticks)?;
                let (tuplet_start, tuplet_stop, tuplet_style) = read_tuplet_marks(element);
                let target = measures[staff].voice_mut(voice);
                pad(target, gap);
                target.events.push(Event::Rest(Rest {
                    id: Id::UNASSIGNED,
                    // `measure="yes"` is the source saying the rest lasts the
                    // bar, which is a length in its own right; whatever
                    // `<type>` it also carried would only be a value standing
                    // in for that length.
                    duration: if rest.attribute("measure") == Some("yes")
                        || self.is_whole_bar_rest(element, &duration, onset, ticks)
                    {
                        Duration::Measure
                    } else {
                        duration
                    },
                    visible: element.attribute("print-object") != Some("no"),
                    spaced_when_hidden: false,
                    tuplet_start,
                    tuplet_stop,
                    tuplet_style,
                    directions,
                    clef_change,
                    fermata: read_fermata(element),
                    cue: read_cue(element).0,
                    position: read_display_position(rest),
                }));
                let event = target.events.len() - 1;
                self.align_landed(&mut target.events, event, onset, landed);
                bar.starts.entry((staff, voice)).or_default().push((
                    onset,
                    ticks.unwrap_or_default(),
                    event,
                ));
                // Only the first event at the greatest onset keeps the slot:
                // voice 1 is read before voice 2, and an equal onset should
                // not let voice 2 steal a direction that belongs to voice 1.
                bar.latest
                    .entry(staff)
                    .and_modify(|recorded| {
                        if onset > recorded.2 {
                            *recorded = (voice, event, onset);
                        }
                    })
                    .or_insert((voice, event, onset));
            }
            // Unreachable: the early return above already sent back anything
            // that is neither a rest nor a note this reader recognises.
            None => {
                let Some(note) = sounded.as_ref() else {
                    return Ok(());
                };
                self.push_chord(
                    measures, bar, element, note, staff, voice, voice, onset, ticks, gap, shift,
                )?;
            }
        }

        // A later `<chord/>` joins this event by its onset; a grace or a
        // chord continuation never updates `placed`, since neither starts a
        // moment of its own for one to join.
        if !is_chord_continuation {
            bar.placed = Some(Placed {
                staff,
                voice,
                onset,
            });
        }
        Ok(())
    }

    /// Pushes the chord `element` describes for `note` into `(staff, voice)`
    /// at `onset`, after a hole of `gap`, and records everything that hangs
    /// off it.
    ///
    /// The one path both an ordinary event and a crossed `<chord/>` head push
    /// through, since both need the same directions, tuplet marks, graces,
    /// lyrics and curve bookkeeping — just at a caller-chosen place rather
    /// than always at the cursor. `source_voice` is where waiting graces and
    /// grace-end curves are taken from; it differs from `voice` only for a
    /// crossed head, whose graces belong to the voice the source wrote it in,
    /// not the one it lands in — every other caller passes the same voice
    /// for both. `ticks` is passed in rather than read again, since the
    /// caller already needed it to place the note. `shift` becomes the
    /// chord's `staff_shift`, from `staff_of` at the caller.
    #[allow(clippy::too_many_arguments)]
    fn push_chord(
        &mut self,
        measures: &mut [StaffMeasure],
        bar: &mut BarState,
        element: &Element,
        note: &Note,
        staff: usize,
        voice: u8,
        source_voice: u8,
        onset: Beats,
        ticks: Option<Beats>,
        gap: Beats,
        shift: i8,
    ) -> Result<(), MusicXmlError> {
        let measure = self.numbers.len();
        let first_end = self.ends.len();
        let mut directions = self.take_pending(measures, bar, staff, voice, onset);
        let landed = directions.len();
        directions.extend(read_notation_dynamics(element));
        let clef_change = self.take_pending_clef(staff, onset);
        let duration = self.read_duration(element, ticks)?;
        // A two-chord tremolo's chords carry no bracket, whatever a `<tuplet>`
        // notation on this note says.
        let (tuplet_start, tuplet_stop, tuplet_style) = if is_tremolo_pair_boundary(element) {
            (false, false, TupletStyle::default())
        } else {
            read_tuplet_marks(element)
        };
        let graces = bar
            .graces
            .remove(&(staff, source_voice))
            .unwrap_or_default();
        let lyrics = read_lyrics(element);
        let (cue, cue_sounds) = read_cue(element);
        let target = measures[staff].voice_mut(voice);
        pad(target, gap);
        target.events.push(Event::Chord(Chord {
            id: Id::UNASSIGNED,
            duration,
            notes: vec![note.clone()],
            graces,
            stem: read_stem(element),
            staff_shift: shift,
            beams: read_beams(element),
            flat_beam: false,
            tuplet_start,
            tuplet_stop,
            tuplet_style,
            articulations: read_articulations(element),
            directions,
            clef_change,
            fermata: read_fermata(element),
            arpeggio: read_arpeggio(element),
            tremolo: read_tremolo(element),
            ornament: read_ornament(element),
            lyrics,
            // `print-spacing` is written per `<note>`, but the model keeps
            // one flag per chord, so the note that opens the chord decides
            // it, same as `stem` and the other chord-wide fields above.
            spaced_when_hidden: element.attribute("print-spacing") != Some("no"),
            cue,
            cue_sounds,
        }));
        let event = target.events.len() - 1;
        self.align_landed(&mut target.events, event, onset, landed);
        bar.starts.entry((staff, voice)).or_default().push((
            onset,
            ticks.unwrap_or_default(),
            event,
        ));
        bar.latest
            .entry(staff)
            .and_modify(|recorded| {
                if onset > recorded.2 {
                    *recorded = (voice, event, onset);
                }
            })
            .or_insert((voice, event, onset));
        let note_place = Place {
            measure,
            staff,
            voice,
            event,
            grace: None,
            note: Some(0),
        };
        self.ends.extend(tie_end(element, note, note_place));
        self.ends.extend(read_glissandi(element, note_place));
        self.ends.extend(read_slurs(
            element,
            Place {
                measure,
                staff,
                voice,
                event,
                grace: None,
                note: None,
            },
        ));
        self.ends.extend(read_wavy_lines(
            element,
            Place {
                measure,
                staff,
                voice,
                event,
                grace: None,
                note: None,
            },
        ));
        bar.chords.push(BarChord {
            onset,
            place: Place {
                measure,
                staff,
                voice,
                event,
                grace: None,
                note: None,
            },
        });
        // A grace waiting on `source_voice` was placed there under the
        // source's own voice, but the note it ornaments has just landed in
        // `voice` instead: its curve end must follow.
        for mut end in bar
            .grace_ends
            .remove(&(staff, source_voice))
            .unwrap_or_default()
        {
            end.at.voice = voice;
            end.at.event = event;
            self.ends.push(end);
        }
        stamp(&mut self.ends[first_end..], onset);
        Ok(())
    }

    /// The written duration of a note or rest.
    ///
    /// `<type>` is authoritative when present; otherwise the value and its dots
    /// are those that last the `<duration>`, with any tuplet divided back out.
    /// A length no single value has is left exact, for
    /// [`crate::lengths::write_out`] to write once the whole score is read.
    fn read_duration(
        &self,
        element: &Element,
        ticks: Option<Beats>,
    ) -> Result<Duration, MusicXmlError> {
        let dots = element.children("dot").count().min(usize::from(u8::MAX)) as u8;
        let tuplet = read_tuplet(element);
        if let Some(value) = element.child_text("type").and_then(NoteValue::parse) {
            return Ok(Duration::Written {
                value,
                dots,
                tuplet,
            });
        }
        let sounding = ticks.ok_or_else(|| MusicXmlError::NoteWithoutLength {
            part: self.id.to_owned(),
        })?;
        let base = undotted(sounding, 0, tuplet);
        // Ticks do not divide into every tuplet, so a member's length may be
        // one tick off its value.
        let slack = match tuplet {
            Some(_) => base / Beats::from_integer(64),
            None => Beats::from_integer(0),
        };
        let single = NoteValue::ALL.into_iter().find_map(|value| {
            (0..=2u8)
                .find(|&dots| {
                    let length = Duration::dotted(value, dots).whole_notes(&TimeSignature::Free);
                    length - slack <= base && base <= length + slack
                })
                .map(|dots| (value, dots))
        });
        if let Some((value, dots)) = single {
            return Ok(Duration::Written {
                value,
                dots,
                tuplet,
            });
        }
        // An unprinted note is often written for playback alone, in a length
        // far from any value, and is not worth moving its neighbours for.
        let printed = element.attribute("print-object") != Some("no");
        let binary = *sounding.denom() <= 256 && sounding.denom().unsigned_abs().is_power_of_two();
        // A rest of a few ticks can vanish when written; a note that short
        // stands for something only from half the shortest value up.
        let long_enough = if element.child("rest").is_some() {
            sounding > Beats::from_integer(0)
        } else {
            sounding >= lengths::LEAST_WRITTEN_OUT
        };
        if tuplet.is_none() && long_enough && (printed || binary) {
            return Ok(Duration::Exact(sounding));
        }
        // Shorter than any value, zero, or an odd tuplet member: the longest
        // value that fits, or the shortest there is, keeps the note.
        Ok(Duration::Written {
            value: NoteValue::closest_at_most(undotted(sounding, dots, tuplet))
                .unwrap_or(NoteValue::TwoHundredFiftySixth),
            dots,
            tuplet,
        })
    }

    /// Whether a rest is the whole-bar rest without saying `measure="yes"`.
    ///
    /// Finale writes a bar's rest in 3/8 or 6/8 as `<type>whole</type>` with
    /// the bar's own `<duration>`; read as a written whole it would run past
    /// the barline. A rest with no `<type>` that fills the bar is one too.
    fn is_whole_bar_rest(
        &self,
        element: &Element,
        duration: &Duration,
        onset: Beats,
        ticks: Option<Beats>,
    ) -> bool {
        if onset != Beats::from_integer(0) {
            return false;
        }
        if element.child("type").is_none() {
            return self
                .time
                .as_ref()
                .is_some_and(|time| time.is_printed() && ticks == Some(time.measure_length()));
        }
        let Duration::Written {
            value: NoteValue::Whole,
            dots: 0,
            tuplet: None,
        } = duration
        else {
            return false;
        };
        let bar = self
            .time
            .as_ref()
            .map_or(Beats::from_integer(1), TimeSignature::measure_length);
        ticks == Some(bar) && bar != Beats::from_integer(1)
    }

    /// Reads a `<duration>` child and converts it with the current divisions.
    fn read_ticks(&self, element: &Element) -> Result<Option<Beats>, MusicXmlError> {
        let Some(text) = element.child_text("duration") else {
            return Ok(None);
        };
        let ticks = parse_decimal(text).ok_or_else(|| invalid_value("duration", text))?;
        let divisions = self
            .divisions
            .ok_or_else(|| MusicXmlError::MissingDivisions {
                part: self.id.to_owned(),
            })?;
        ticks_to_whole_notes(ticks, divisions)
            .map(Some)
            .ok_or_else(|| invalid_value("duration", text))
    }

    /// A `<direction>`'s `<offset>`, in whole notes from where the cursor
    /// stood when it was read.
    ///
    /// Missing, unparsable, or read before any `<divisions>` has been seen —
    /// all read as zero, which is what leaves an offsetless direction exactly
    /// where it always landed.
    fn read_offset(&self, element: &Element) -> Beats {
        let Some(text) = element.child_text("offset") else {
            return Beats::from_integer(0);
        };
        let (Some(ticks), Some(divisions)) = (parse_decimal(text), self.divisions) else {
            return Beats::from_integer(0);
        };
        if divisions <= Beats::from_integer(0) {
            return Beats::from_integer(0);
        }
        // An offset spanning dozens of bars cannot mean anything a source
        // actually wrote; clamping it keeps the conversion below, and the
        // cursor arithmetic the caller does with the result, from overflowing
        // on a value this large. A divisions value too large even to scale by
        // 64 without overflowing can only come from an absurd `<divisions>`
        // in the first place, so it falls back to zero like any other
        // unreadable offset.
        let Some(bound_numer) = divisions.numer().checked_mul(64) else {
            return Beats::from_integer(0);
        };
        let bound = Beats::new(bound_numer, *divisions.denom());
        let ticks = ticks.clamp(-bound, bound);
        ticks_to_whole_notes(ticks, divisions).unwrap_or_else(|| Beats::from_integer(0))
    }

    /// Moves the first `landed` directions of `events[event]` — the ones
    /// `take_pending` landed against the source's `onset` — onto the event's
    /// onset in the model.
    ///
    /// A hidden note without a `<type>` is read as a written value that need
    /// not last as long as its ticks, so the model's onsets (the sum of the
    /// written durations) drift from the source's. An offset measured from
    /// the source's onset would then put the direction at the wrong moment.
    fn align_landed(&self, events: &mut [Event], event: usize, onset: Beats, landed: usize) {
        let time = self
            .time
            .clone()
            .unwrap_or_else(|| TimeSignature::new(4, 4));
        let drift = onset - model_onset(&events[..event], &time);
        if drift != Beats::from_integer(0) {
            for direction in &mut event_directions_mut(&mut events[event])[..landed] {
                direction.offset += drift;
            }
        }
    }

    /// Removes and returns the directions pending on `staff` that a note or
    /// rest starting at `onset` in `voice` is far enough along to take, in the
    /// order they were read; the rest keep waiting.
    ///
    /// A voiceless direction read after a `<backup>` stands at the moment the
    /// cursor was moved back to, which an earlier voice may already sound. One
    /// that falls before this event's onset goes to that earlier voice's event
    /// instead, so it is not hung on a later event of whichever voice is read
    /// next.
    fn take_pending(
        &mut self,
        measures: &mut [StaffMeasure],
        bar: &mut BarState,
        staff: usize,
        voice: u8,
        onset: Beats,
    ) -> Vec<Direction> {
        let time = self
            .time
            .clone()
            .unwrap_or_else(|| TimeSignature::new(4, 4));
        let mut taken = Vec::new();
        let mut waiting = Vec::with_capacity(self.pending.len());
        for mut entry in std::mem::take(&mut self.pending) {
            if entry.staff != staff || entry.at > onset {
                waiting.push(entry);
                continue;
            }
            let earlier = if entry.at < onset {
                event_starting_at(bar, staff, entry.at, Some(voice))
            } else {
                None
            };
            match earlier {
                Some((other, event)) => {
                    bar.hairpin_landed(&entry, other);
                    let events = &mut measures[staff].voice_mut(other).events;
                    entry.direction.offset = entry.at - model_onset(&events[..event], &time);
                    event_directions_mut(&mut events[event]).push(entry.direction);
                }
                None => {
                    bar.hairpin_landed(&entry, voice);
                    land(&mut entry.direction, entry.at, onset);
                    taken.push(entry.direction);
                }
            }
        }
        self.pending = waiting;
        taken
    }

    /// Removes the clefs pending on `staff` that a note or rest starting at
    /// `onset` is far enough along to take, keeping the last of them where
    /// more than one qualifies.
    fn take_pending_clef(&mut self, staff: usize, onset: Beats) -> Option<Clef> {
        let mut taken = None;
        let mut waiting = Vec::with_capacity(self.pending_clefs.len());
        for entry in std::mem::take(&mut self.pending_clefs) {
            if entry.staff == staff && entry.at <= onset {
                taken = Some(entry.clef);
            } else {
                waiting.push(entry);
            }
        }
        self.pending_clefs = waiting;
        taken
    }

    /// Opens and closes octave lines as the bar's `<octave-shift>`s say, in the
    /// order of their moments.
    fn place_octave_lines(&mut self, bar: &mut BarState) {
        let mut shifts = std::mem::take(&mut bar.octave_shifts);
        // Stable: shifts at one moment keep the order they were written in.
        shifts.sort_by_key(|shift| shift.at);
        for moment in shifts.chunk_by(|a, b| a.at == b.at) {
            // A stop closes a line already open before one starting at the
            // same moment takes its number. With none open it closes that
            // one, which covers no chord unless an offset says otherwise.
            let mut unmatched = Vec::new();
            for shift in moment {
                if let OctaveShiftEvent::Stop { number } = shift.event {
                    match self
                        .open_octaves
                        .get_mut(&(shift.staff, number))
                        .and_then(Vec::pop)
                    {
                        Some(line) => self.close_octave_line(bar, shift, line),
                        None => unmatched.push((shift, number)),
                    }
                }
            }
            for shift in moment {
                if let OctaveShiftEvent::Start { octaves, number } = shift.event {
                    self.open_octaves
                        .entry((shift.staff, number))
                        .or_default()
                        .push(OpenOctave {
                            octaves,
                            from: None,
                            at: shift.at,
                            read: shift.read,
                            moved_back: shift.moved_back,
                        });
                }
            }
            for (shift, number) in unmatched {
                if let Some(line) = self
                    .open_octaves
                    .get_mut(&(shift.staff, number))
                    .and_then(Vec::pop)
                {
                    self.close_octave_line(bar, shift, line);
                }
            }
        }
        // A line no chord has followed yet begins on the first one of a later
        // bar, however many bars that takes.
        for (&(staff, _), lines) in &mut self.open_octaves {
            for line in lines.iter_mut().filter(|line| line.from.is_none()) {
                line.from = bar.first_chord(staff, line).map(|chord| chord.place);
                line.at = Beats::from_integer(0);
                line.read = 0;
                line.moved_back = false;
            }
        }
    }

    /// Ends `line` on the last chord to start before the moment of `stop`, in
    /// whichever voice. A line with no chord between its start and its stop is
    /// dropped.
    fn close_octave_line(&mut self, bar: &BarState, stop: &OctaveShift, line: OpenOctave) {
        // A first chord in this bar bounds the last one from below.
        let (from, not_before) = match line.from {
            Some(from) => (from, None),
            None => match bar.first_chord(stop.staff, &line) {
                Some(chord) => (chord.place, Some(chord.onset)),
                None => return,
            },
        };
        let preceding = bar.preceding_chord(stop.staff, stop.read);
        // A negative offset onto the chord just written means that chord is
        // covered: Finale writes a stop after its last note with one, which
        // on a note short enough reaches the note's onset.
        let covered = |index: usize, chord: &BarChord| {
            chord.place.staff == stop.staff
                && (chord.onset < stop.at
                    || (stop.moved_back && Some(index) == preceding && chord.onset == stop.at))
        };
        // Of several chords at the last moment, the one in the voice the line
        // started in, unless the stop says it belongs to the voice it is
        // written in.
        let last = bar
            .chords
            .iter()
            .enumerate()
            .filter(|&(index, chord)| covered(index, chord))
            .max_by_key(|&(index, chord)| {
                let precedes = Some(index) == preceding;
                (
                    chord.onset,
                    stop.voiced && precedes,
                    chord.place.voice == from.voice,
                    precedes,
                    Reverse(index),
                )
            })
            .map(|(_, &chord)| chord);
        let to = match last {
            Some(last) if not_before.is_none_or(|first| last.onset >= first) => last.place,
            None if not_before.is_none() => match self.last_chord.get(&stop.staff) {
                Some(&place) => place,
                None => return,
            },
            _ => return,
        };
        self.octave_lines.push(OctaveLine {
            octaves: line.octaves,
            from,
            to,
        });
    }

    /// Whether `staff` already reads in some clef: stated by this bar, left
    /// pending in it, or stated by an earlier one.
    fn has_clef(&self, staff: usize, measures: &[StaffMeasure]) -> bool {
        measures
            .get(staff)
            .is_some_and(|measure| measure.attributes.clef.is_some())
            || self.pending_clefs.iter().any(|entry| entry.staff == staff)
            || self.staves.get(staff).is_some_and(|earlier| {
                earlier
                    .measures
                    .iter()
                    .any(|measure| measure.attributes.clef.is_some())
            })
    }

    fn push_measure(
        &mut self,
        number: u32,
        mut measures: Vec<StaffMeasure>,
        system_break: Option<Break>,
    ) {
        let count = self.staff_count.max(measures.len()).max(1);
        self.staff_count = count;
        self.grow_staves(count);
        // Read after every child of the bar (in particular its
        // `<attributes>`) so a marker anywhere in the bar has already taken
        // effect, matching how Finale places it in the bar it opens.
        self.ensure_hidden(count);
        let hidden = self.hidden.clone();
        self.styles.resize(self.styles.len().max(count), None);
        measures.resize_with(count, StaffMeasure::default);
        for (staff, (staff_state, mut measure)) in self.staves.iter_mut().zip(measures).enumerate()
        {
            let overruled = std::mem::take(&mut measure.overruled);
            if !overruled.is_empty() {
                self.overruled
                    .insert((self.numbers.len(), staff), overruled);
            }
            staff_state.measures.push(measure.into_measure(
                number,
                hidden[staff],
                self.styles[staff],
                system_break,
            ));
        }
        for (staff, style) in std::mem::take(&mut self.later_styles) {
            self.set_style(staff, style);
        }
        self.numbers.push(number);
    }

    /// Sets the slash style of one staff, or of all of them.
    fn set_style(&mut self, staff: Option<usize>, style: Option<BarStyle>) {
        let count = staff.map_or(self.staff_count, |staff| staff + 1);
        self.styles.resize(self.styles.len().max(count), None);
        match staff {
            Some(staff) => self.styles[staff] = style,
            None => self.styles.fill(style),
        }
    }

    /// Grows `hidden` to at least `count` staves, a newly seen staff
    /// defaulting to shown since nothing has marked it otherwise.
    fn ensure_hidden(&mut self, count: usize) {
        if self.hidden.len() < count {
            self.hidden.resize(count, false);
        }
    }

    fn grow_staves(&mut self, count: usize) {
        while self.staves.len() < count {
            let measures = self
                .numbers
                .iter()
                .map(|&number| Measure::new(number))
                .collect();
            self.staves.push(Staff::new(measures));
        }
    }
}

/// One staff's share of a measure while it is being filled.
#[derive(Default)]
struct StaffMeasure {
    attributes: MeasureAttributes,
    /// Those of the key in `attributes`.
    overruled: OverruledSteps,
    voices: Vec<Voice>,
    left_barline: Option<Barline>,
    right_barline: Barline,
    multiple_rest: Option<u32>,
    repeat_times: Option<u8>,
    ending_start: Option<Vec<u8>>,
    ending_stop: Option<EndingStop>,
}

impl StaffMeasure {
    /// The voice with this number, appended in first-appearance order.
    fn voice_mut(&mut self, number: u8) -> &mut Voice {
        let index = match self.voices.iter().position(|voice| voice.number == number) {
            Some(index) => index,
            None => {
                self.voices.push(Voice::new(number));
                self.voices.len() - 1
            }
        };
        &mut self.voices[index]
    }

    fn into_measure(
        mut self,
        number: u32,
        hidden_in_source: bool,
        style: Option<BarStyle>,
        system_break: Option<Break>,
    ) -> Measure {
        // A measure's voices are held in ascending order of number, so that a
        // voice removed and put back by an undo lands where it was. The source
        // presents them in whatever order it writes them in.
        self.voices.sort_by_key(|voice| voice.number);
        Measure {
            id: Id::UNASSIGNED,
            number,
            attributes: self.attributes,
            voices: self.voices,
            left_barline: self.left_barline,
            right_barline: self.right_barline,
            multiple_rest: self.multiple_rest,
            repeat_times: self.repeat_times,
            ending_start: self.ending_start,
            ending_stop: self.ending_stop,
            hidden_in_source,
            system_break,
            part_break: None,
            staff_size: None,
            closing_clef: None,
            style,
        }
    }
}

fn ensure_staves(measures: &mut Vec<StaffMeasure>, count: usize) {
    if measures.len() < count {
        measures.resize_with(count, StaffMeasure::default);
    }
}

/// The staves a `number` attribute names, or every staff when it is absent.
fn staves_named<'a>(
    measures: &'a mut Vec<StaffMeasure>,
    number: Option<&str>,
) -> impl Iterator<Item = &'a mut StaffMeasure> {
    let (skip, take) = match number {
        Some(_) => {
            let staff = staff_index(number);
            ensure_staves(measures, staff + 1);
            (staff, 1)
        }
        None => (0, usize::MAX),
    };
    measures.iter_mut().skip(skip).take(take)
}

/// Converts a MusicXML tick count into whole notes.
///
/// `divisions` counts ticks per quarter note, so a whole note is four of
/// them. Both are `Beats` because MusicXML types `<divisions>` and
/// `<duration>` as decimals, not integers. The arithmetic is done through
/// checked `i64` multiplication rather than `Ratio`'s operators so that an
/// absurdly large decimal — many fractional digits on both sides — fails to
/// convert instead of overflowing and panicking.
fn ticks_to_whole_notes(ticks: Beats, divisions: Beats) -> Option<Beats> {
    if divisions <= Beats::from_integer(0) {
        return None;
    }
    let numerator = ticks.numer().checked_mul(*divisions.denom())?;
    let denominator = ticks
        .denom()
        .checked_mul(*divisions.numer())?
        .checked_mul(4)?;
    if denominator == 0 {
        return None;
    }
    Some(Beats::new(numerator, denominator))
}

/// Strips the dots and the tuplet factor from a sounding length, leaving the
/// plain note value that `<type>` would have named.
fn undotted(sounding: Beats, dots: u8, tuplet: Option<TupletRatio>) -> Beats {
    let dots = u32::from(dots.min(8));
    let mut base = sounding / Beats::new((1i64 << (dots + 1)) - 1, 1i64 << dots);
    if let Some(tuplet) = tuplet {
        base *= Beats::new(
            i64::from(tuplet.actual.max(1)),
            i64::from(tuplet.normal.max(1)),
        );
    }
    base
}

fn read_key(key: &Element) -> Option<(Key, OverruledSteps)> {
    if let Some(fifths) = key
        .child_text("fifths")
        .and_then(|text| text.parse::<i8>().ok())
    {
        return Some((Key::Fifths(fifths), Vec::new()));
    }
    // A key with no `<fifths>` names its own accidentals instead, as a run of
    // `<key-step>` each followed by its alteration and, optionally, the symbol
    // to draw. They are siblings rather than nested and the symbol is optional,
    // so only document order says which belongs to which.
    let mut accidentals: Vec<(Step, i8, Option<Accidental>)> = Vec::new();
    for child in key.children_all() {
        let text = child.text();
        match child.name() {
            "key-step" => {
                if let Some(step) = text.and_then(Step::parse) {
                    accidentals.push((step, 0, None));
                }
            }
            "key-alter" => {
                if let Some((_, alter, _)) = accidentals.last_mut()
                    && let Some(read) = text.and_then(|text| text.parse::<f64>().ok())
                {
                    *alter = (read * 2.0).round() as i8;
                }
            }
            "key-accidental" => {
                if let Some((_, _, drawn)) = accidentals.last_mut() {
                    *drawn = text.and_then(parse_accidental);
                }
            }
            _ => {}
        }
    }
    let overruled = accidentals
        .iter()
        .filter_map(|&(step, quarters, drawn)| {
            let sign = drawn?.quarters();
            (sign % 2 != 0 && quarters % 2 == 0).then_some((step, quarters, sign))
        })
        .collect();
    // The source's own choice of symbol wins; otherwise the alteration names
    // one, and an alteration past a double sharp or flat is a signature this
    // engraver cannot draw.
    let drawn: Vec<(Step, Accidental)> = accidentals
        .into_iter()
        .filter_map(|(step, quarters, drawn)| {
            // The alteration is read in quarter-tones so that a half-sharp is
            // not silently rounded into a sharp.
            drawn
                .or_else(|| Accidental::of_quarters(quarters, QuarterForm::default()))
                .map(|accidental| (step, accidental))
        })
        .collect();
    // Nothing readable in it: the previous signature is left standing rather
    // than replaced by an empty one.
    (!drawn.is_empty()).then_some((Key::Custom(drawn), overruled))
}

fn read_time(time: &Element) -> Option<TimeSignature> {
    if time.child("senza-misura").is_some() {
        return Some(TimeSignature::Free);
    }
    // An additive metre writes its numerator as `3+2`. A file that instead
    // gives several `<beats>`/`<beat-type>` pairs is stating two metres at
    // once, which this model cannot say; the first pair is read and the rest
    // ignored rather than the whole metre being dropped.
    let groups: Vec<u8> = time
        .child_text("beats")?
        .split('+')
        .map(|part| part.trim().parse::<u8>())
        .collect::<Result<_, _>>()
        .ok()?;
    let beat_type = time.child_text("beat-type")?.parse::<u8>().ok()?;
    let symbol = match time.attribute("symbol") {
        Some("common") => TimeSymbol::Common,
        Some("cut") => TimeSymbol::Cut,
        _ => TimeSymbol::Numeric,
    };
    Some(TimeSignature::grouped(groups, beat_type).with_symbol(symbol))
}

/// How far the part's written pitch sits from what it sounds.
///
/// `<double/>` — an octave down on top of the rest — is not read: it belongs
/// to a part written at one octave and played at another, which is a playback
/// concern rather than a notational one.
fn read_transpose(transpose: &Element) -> Transpose {
    let read = |name: &str| {
        transpose
            .child_text(name)
            .and_then(|text| text.parse::<i8>().ok())
            .unwrap_or(0)
    };
    Transpose {
        chromatic: read("chromatic"),
        diatonic: read("diatonic"),
        octave_change: read("octave-change"),
    }
}

fn read_clef(element: &Element) -> Option<Clef> {
    let shape = match element.child_text("sign")? {
        "G" => ClefShape::G,
        "F" => ClefShape::F,
        "C" => ClefShape::C,
        "percussion" => ClefShape::Percussion,
        // TAB, jianpu and `none` describe staves this model cannot draw.
        _ => return None,
    };
    let default_line = match shape {
        ClefShape::G => 2,
        ClefShape::F => 4,
        ClefShape::C | ClefShape::Percussion => 3,
    };
    let line = element
        .child_text("line")
        .and_then(|text| text.parse::<u8>().ok())
        .unwrap_or(default_line);
    let octave_change = element
        .child_text("clef-octave-change")
        .and_then(|text| text.parse::<i8>().ok())
        .unwrap_or(0);
    Some(Clef {
        shape,
        line,
        octave_change,
    })
}

/// A note, however it says where it goes. `visible` is read here rather than
/// by its callers, so it comes out right whether `element` is an event's
/// first note, a `<chord/>` member, or a grace: every one of them is its own
/// `<note>` and carries its own `print-object`.
fn read_note(element: &Element) -> Option<Note> {
    read_pitched_note(element).or_else(|| read_unpitched_note(element))
}

/// The `<display-step>` and `<display-octave>` of an `<unpitched>` or `<rest>`.
/// Both or neither: a half-stated position is no position, and the source
/// means the engraver's own place (the middle line for a drum) when it says
/// nothing.
fn read_display_position(element: &Element) -> Option<(Step, i8)> {
    let step = element.child_text("display-step").and_then(Step::parse)?;
    let octave = element
        .child_text("display-octave")
        .and_then(|text| text.parse::<i8>().ok())?;
    Some((step, octave))
}

/// An unpitched note: a drum, and the line the source puts it on.
fn read_unpitched_note(element: &Element) -> Option<Note> {
    let unpitched = element.child("unpitched")?;
    Some(Note {
        id: Id::UNASSIGNED,
        placement: NotePlacement::Unpitched {
            display: read_display_position(unpitched),
            sound: None,
        },
        head: read_head(element),
        filled: read_filled(element),
        accidental: read_accidental(element),
        visible: element.attribute("print-object") != Some("no"),
        fingering: read_fingering(element),
        accidental_parentheses: read_accidental_parentheses(element),
    })
}

fn read_pitched_note(element: &Element) -> Option<Note> {
    let pitch = element.child("pitch")?;
    let step = Step::parse(pitch.child_text("step")?)?;
    // `<alter>` is a decimal so that microtones can be spelled; the model
    // counts quarter-tones, so a half-sharp arrives exact and only something
    // finer still rounds.
    let alter_quarters = pitch
        .child_text("alter")
        .and_then(|text| text.parse::<f64>().ok())
        .map_or(0, |alter| (alter * 2.0).round() as i8);
    let octave = pitch
        .child_text("octave")
        .and_then(|text| text.parse::<i8>().ok())
        .unwrap_or(4);
    let accidental = read_accidental(element).or_else(|| sign_by_pitch(element, alter_quarters));
    Some(Note {
        id: Id::UNASSIGNED,
        placement: NotePlacement::Pitched(Pitch::altered(step, alter_quarters, octave)),
        head: read_head(element),
        filled: read_filled(element),
        accidental,
        visible: element.attribute("print-object") != Some("no"),
        fingering: read_fingering(element),
        // Parentheses mean nothing without a sign, so until `pitch_by_sign`
        // has run they also mark a note whose sign is not one of ours and got
        // no stand-in: such a note is not an unsigned one.
        accidental_parentheses: match accidental {
            Some(_) => read_accidental_parentheses(element),
            None => element.child("accidental").is_some(),
        },
    })
}

/// The finger numbers written against one note, from `notations/technical`.
///
/// The model keeps one fingering per note, so the first plain one wins: a
/// substitution or an alternate fingering is a second number for the same
/// note, and an empty element names no finger at all.
fn read_fingering(element: &Element) -> Option<Fingering> {
    element
        .children("notations")
        .flat_map(|notations| notations.children("technical"))
        .flat_map(|technical| technical.children("fingering"))
        .filter(|fingering| {
            fingering.attribute("substitution") != Some("yes")
                && fingering.attribute("alternate") != Some("yes")
        })
        .find_map(|fingering| {
            Some(Fingering {
                text: fingering.text()?.to_owned(),
                placement: match fingering.attribute("placement") {
                    Some("above") => Some(Placement::Above),
                    Some("below") => Some(Placement::Below),
                    _ => None,
                },
            })
        })
}

/// A tie is spelled twice in MusicXML: `<tie>` for playback and `<tied>` inside
/// `<notations>` for what is drawn. Either one is enough to mark the note.
fn read_ties(element: &Element) -> (bool, bool) {
    let mut start = false;
    let mut stop = false;
    let tied = element
        .children("notations")
        .flat_map(|notations| notations.children("tied"));
    for tie in element.children("tie").chain(tied) {
        match tie.attribute("type") {
            Some("start") => start = true,
            Some("stop") => stop = true,
            // A note in the middle of a tie chain both ends and starts one.
            Some("continue") => {
                start = true;
                stop = true;
            }
            _ => {}
        }
    }
    (start, stop)
}

/// A shape this engraver cannot draw is written as an ordinary head rather
/// than dropping the note.
fn read_head(element: &Element) -> NoteheadShape {
    element
        .child_text("notehead")
        .and_then(NoteheadShape::parse)
        .unwrap_or_default()
}

/// The `filled` attribute of `<notehead>`, which overrides what the note value
/// would choose; `auto` and anything else leave the value to decide.
fn read_filled(element: &Element) -> Option<bool> {
    match element.child("notehead")?.attribute("filled")? {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn read_accidental(element: &Element) -> Option<Accidental> {
    parse_accidental(element.child_text("accidental")?)
}

/// The sign for a printed one that Otofu does not have, so that the page still
/// shows the note is altered. None where the alteration rounds to none, since a
/// natural would say something else.
fn sign_by_pitch(element: &Element, alter_quarters: i8) -> Option<Accidental> {
    element.child_text("accidental")?;
    if alter_quarters == 0 {
        return None;
    }
    Accidental::of_quarters(alter_quarters, QuarterForm::default())
}

/// Whether the source encloses the accidental in parentheses. `cautionary`
/// alone does not: some editions print a cautionary accidental bare.
fn read_accidental_parentheses(element: &Element) -> bool {
    element
        .child("accidental")
        .is_some_and(|accidental| accidental.attribute("parentheses") == Some("yes"))
}

fn parse_accidental(text: &str) -> Option<Accidental> {
    Some(match text {
        "flat-flat" | "double-flat" => Accidental::DoubleFlat,
        "flat" => Accidental::Flat,
        "natural" => Accidental::Natural,
        "sharp" => Accidental::Sharp,
        "sharp-sharp" | "double-sharp" => Accidental::DoubleSharp,
        "quarter-sharp" => Accidental::QuarterSharp,
        "three-quarters-sharp" => Accidental::ThreeQuarterSharp,
        "quarter-flat" => Accidental::QuarterFlat,
        "three-quarters-flat" => Accidental::ThreeQuarterFlat,
        "natural-up" => Accidental::NaturalUp,
        "natural-down" => Accidental::NaturalDown,
        "sharp-up" => Accidental::SharpUp,
        "sharp-down" => Accidental::SharpDown,
        "flat-up" => Accidental::FlatUp,
        "flat-down" => Accidental::FlatDown,
        _ => return None,
    })
}

fn read_stem(element: &Element) -> StemDirection {
    match element.child_text("stem") {
        Some("up") => StemDirection::Up,
        Some("down") => StemDirection::Down,
        Some("none") => StemDirection::None,
        _ => StemDirection::Automatic,
    }
}

/// Where a tuplet opens and closes, and how the one that opens is printed,
/// from the `<notations>` of one note.
///
/// The ratio itself comes from `<time-modification>`; these marks say which
/// notes the bracket spans, which cannot be recovered from the ratio alone
/// because two tuplets of the same ratio may stand next to each other.
///
/// The display comes from the first `type="start"` `<tuplet>` and reads only
/// `show-number`, `bracket` and `placement`. `show-number="none"` hides the
/// number; `actual`, `both` and an absent attribute print the actual number
/// (the ratio form of `both` is not drawn). `bracket="no"` hides the bracket,
/// `"yes"` forces it, and an absent attribute leaves it to the engraver.
/// `placement` picks the side; without it the tuplet follows the stems.
fn read_tuplet_marks(element: &Element) -> (bool, bool, TupletStyle) {
    let mut starts = false;
    let mut stops = false;
    let mut style = TupletStyle::default();
    for notations in element.children("notations") {
        for tuplet in notations.children("tuplet") {
            match tuplet.attribute("type") {
                Some("start") => {
                    if !starts {
                        style = TupletStyle {
                            number: match tuplet.attribute("show-number") {
                                Some("none") => TupletNumber::Hidden,
                                _ => TupletNumber::Actual,
                            },
                            bracket: match tuplet.attribute("bracket") {
                                Some("no") => TupletBracket::Hidden,
                                Some("yes") => TupletBracket::Shown,
                                _ => TupletBracket::Auto,
                            },
                            placement: match tuplet.attribute("placement") {
                                Some("above") => Some(Placement::Above),
                                Some("below") => Some(Placement::Below),
                                _ => None,
                            },
                        };
                    }
                    starts = true;
                }
                Some("stop") => stops = true,
                _ => {}
            }
        }
    }
    (starts, stops, style)
}

/// MusicXML's measure cursor.
///
/// A measure is written as one moving position rather than as parallel voices:
/// notes push it forward, `<backup>` and `<forward>` move it by hand, and a
/// voice picks up wherever it stands. Where each voice last left the cursor is
/// kept alongside it, because that — not the voice's own written length — is
/// what says whether a hole opened up in front of the next note.
#[derive(Default)]
struct Cursor {
    at: Beats,
    ends: BTreeMap<(usize, u8), Beats>,
}

impl Cursor {
    fn moved_by(&mut self, ticks: Beats) {
        self.at = (self.at + ticks).max(Beats::from_integer(0));
    }

    /// Places a note of `ticks` at the cursor, returning the hole left in front
    /// of it in that voice.
    fn take(&mut self, staff: usize, voice: u8, ticks: Option<Beats>) -> Beats {
        let end = self.ends.entry((staff, voice)).or_default();
        let gap = (self.at - *end).max(Beats::from_integer(0));
        let ticks = ticks.unwrap_or_default();
        *end = self.at + ticks;
        self.at += ticks;
        gap
    }

    /// Places a note of `ticks` at `onset` rather than at the cursor, and
    /// leaves the cursor itself untouched.
    ///
    /// A `<chord/>` note on the other staff sounds at the same moment as the
    /// note it joins, not wherever that other staff's own cursor happens to
    /// stand; using it to advance the cursor would displace whatever comes
    /// next on that staff. The caller only calls this where `onset` is at or
    /// after the voice's current end, so `end` moving to `onset + ticks` is
    /// already forward-only; the `max` guards that invariant explicitly
    /// rather than relying on the caller never to change.
    fn place(&mut self, staff: usize, voice: u8, onset: Beats, ticks: Beats) -> Beats {
        let end = self.ends.entry((staff, voice)).or_default();
        let gap = (onset - *end).max(Beats::from_integer(0));
        *end = (onset + ticks).max(*end);
        gap
    }
}

/// Holds a hole in a voice open with rests that are not printed.
///
/// A voice only exists where its notes are, so anything that moved the cursor
/// past it — another voice's notes before a `<backup>`, a `<forward>`, or a
/// note this reader could not represent — leaves a gap that has to be held
/// open, or every later note in the voice slides forward.
fn pad(voice: &mut Voice, mut gap: Beats) {
    let least = NoteValue::TwoHundredFiftySixth.whole_notes();
    while gap >= least {
        let Some(value) = NoteValue::closest_at_most(gap) else {
            break;
        };
        voice
            .events
            .push(Event::Rest(Rest::spacer(Duration::new(value))));
        gap -= value.whole_notes();
    }
    // What is left is shorter than any note value, so no run of them expresses
    // it. Dropping it slides every later note in the voice forward by that
    // much; an exact length holds the hole open at the size it really is.
    if gap > Beats::from_integer(0) {
        voice
            .events
            .push(Event::Rest(Rest::spacer(Duration::Exact(gap))));
    }
}

/// The directions already collected on an event, whichever kind it is.
fn event_directions_mut(event: &mut Event) -> &mut Vec<Direction> {
    match event {
        Event::Chord(chord) => &mut chord.directions,
        Event::Rest(rest) => &mut rest.directions,
    }
}

/// One `<octave-shift>` as a `<direction>` writes it, before it is placed:
/// either the start of a line, carrying how many octaves the notes under it
/// are drawn nearer the staff, or the close of one, named only by its
/// `number`.
enum OctaveShiftEvent {
    Start { octaves: i8, number: u8 },
    Stop { number: u8 },
}

/// The `<octave-shift>`s one `<direction>` carries.
///
/// `continue`, which a source writes on a line resuming after a system
/// break, needs no new spanner end — the model has no notion of a system
/// break to resume across in the first place — and is skipped along with any
/// `type` this reader does not recognise.
fn read_octave_shifts(element: &Element) -> Vec<OctaveShiftEvent> {
    let mut shifts = Vec::new();
    for group in element.children("direction-type") {
        for item in group.children("octave-shift") {
            let number = item
                .attribute("number")
                .and_then(|number| number.parse().ok())
                .unwrap_or(1);
            match item.attribute("type") {
                Some("stop") => shifts.push(OctaveShiftEvent::Stop { number }),
                Some(kind @ ("up" | "down")) => {
                    let size: i8 = match item
                        .attribute("size")
                        .and_then(|size| size.parse::<u32>().ok())
                    {
                        Some(15) => 2,
                        Some(22) => 3,
                        _ => 1,
                    };
                    // MusicXML's `down` moves the staff line down, which is
                    // the 8va case: the notes sound higher than written, so
                    // they are drawn an octave lower still — `octaves`
                    // positive.
                    let octaves = if kind == "down" { size } else { -size };
                    shifts.push(OctaveShiftEvent::Start { octaves, number });
                }
                _ => {}
            }
        }
    }
    shifts
}

/// An element's `<duration>` in whole notes, zero where it has none or cannot
/// be read.
///
/// Uses the same `parse_decimal`/`ticks_to_whole_notes` pair as the main
/// pass's `read_ticks`, so a decimal duration or divisions value converts
/// identically in the pre-scans and there: they must never disagree about
/// where a note sounds.
fn duration_in_whole_notes(element: &Element, divisions: Option<Beats>) -> Beats {
    element
        .child_text("duration")
        .and_then(parse_decimal)
        .zip(divisions)
        .and_then(|(ticks, divisions)| ticks_to_whole_notes(ticks, divisions))
        .unwrap_or_default()
}

/// Where an event following `earlier` starts in the model: the sum of their
/// durations, which is not the source's tick count where a note was read as a
/// value of another length.
fn model_onset(earlier: &[Event], time: &TimeSignature) -> Beats {
    earlier.iter().map(|event| event.whole_notes(time)).sum()
}

/// The first event of `staff` pushed this bar that starts at `at`, by voice
/// number and index, skipping `except` where given.
fn event_starting_at(
    bar: &BarState,
    staff: usize,
    at: Beats,
    except: Option<u8>,
) -> Option<(u8, usize)> {
    bar.starts
        .range((staff, u8::MIN)..=(staff, u8::MAX))
        .filter(|((_, voice), _)| Some(*voice) != except)
        .find_map(|(&(_, voice), starts)| {
            starts
                .iter()
                .find(|&&(onset, _, _)| onset == at)
                .map(|&(_, _, event)| (voice, event))
        })
}

/// Moves every direction standing after its event onto the event it would be
/// read back on.
///
/// `align_landed` adds the drift between the source's onsets and the model's
/// to a landed direction's offset, which can leave a positive offset on an
/// event that is not the staff's latest. A positive offset has no MusicXML form
/// there: written before its event it is read onto a later one. So the
/// direction is moved to the first later event of its voice, then of the later
/// voices, that starts at or after the moment it falls on, or else to the
/// staff's latest event, which a direction after the last note is read onto. A
/// hairpin stop whose start is read after that event is read back where it is.
/// Moved directions go ahead of the target's own, in the order they were read.
fn reland_drifted_directions(measure: &mut StaffMeasure, time: &TimeSignature) {
    // Voices in ascending number, as the finished measure holds them and the
    // writer writes them.
    let mut order: Vec<usize> = (0..measure.voices.len()).collect();
    order.sort_by_key(|&voice| measure.voices[voice].number);
    let mut slots = Vec::new();
    for &voice in &order {
        let mut onset = Beats::from_integer(0);
        for (event, held) in measure.voices[voice].events.iter().enumerate() {
            slots.push((voice, event, onset));
            onset += held.whole_notes(time);
        }
    }
    let Some(&latest) = slots
        .iter()
        .reduce(|best, slot| if slot.2 > best.2 { slot } else { best })
    else {
        return;
    };

    let latest_position = slots.iter().position(|&slot| slot == latest);
    let starts_after_latest: Vec<(usize, u8)> = slots
        .iter()
        .enumerate()
        .filter(|&(position, _)| Some(position) > latest_position)
        .flat_map(|(position, &(voice, event, _))| {
            measure.voices[voice].events[event]
                .directions()
                .iter()
                .filter_map(move |direction| match direction.kind {
                    DirectionKind::HairpinStart { number, .. } => Some((position, number)),
                    _ => None,
                })
        })
        .collect();

    let mut moved: Vec<((usize, usize), Vec<Direction>)> = Vec::new();
    for (position, &(voice, event, onset)) in slots.iter().enumerate() {
        if (voice, event, onset) == latest {
            continue;
        }
        let directions = event_directions_mut(&mut measure.voices[voice].events[event]);
        if !directions
            .iter()
            .any(|direction| direction.offset > Beats::from_integer(0))
        {
            continue;
        }
        for mut direction in std::mem::take(directions) {
            let at = onset + direction.offset;
            // `slots` is in reading order, so what follows this event in it is
            // the rest of its voice and then the later voices.
            let later = slots[position + 1..].iter().find(|slot| slot.2 >= at);
            let stays = later.is_none()
                && matches!(direction.kind, DirectionKind::HairpinStop { number }
                    if starts_after_latest
                        .iter()
                        .any(|&(start, other)| start <= position && other == number));
            if direction.offset > Beats::from_integer(0) && !stays {
                let target = later.unwrap_or(&latest);
                direction.offset = at - target.2;
                match moved
                    .iter_mut()
                    .find(|(key, _)| *key == (target.0, target.1))
                {
                    Some((_, held)) => held.push(direction),
                    None => moved.push(((target.0, target.1), vec![direction])),
                }
            } else {
                event_directions_mut(&mut measure.voices[voice].events[event]).push(direction);
            }
        }
    }
    for ((voice, event), mut held) in moved {
        let directions = event_directions_mut(&mut measure.voices[voice].events[event]);
        held.append(directions);
        *directions = held;
    }
}

/// Sets a landed direction's offset to the distance between where it was
/// written (`at`) and the onset it landed on, both measured from the same bar
/// start, so that it still stands at the moment the source wrote. Where the
/// event's model onset is not known yet, `align_landed` corrects the result.
fn land(direction: &mut Direction, at: Beats, onset: Beats) {
    direction.offset = at - onset;
}

/// `<harmony>`'s content: a chord name, or `None` when the source gives no
/// readable root — the one thing without which a chord name means nothing.
fn read_harmony(element: &Element) -> Option<Harmony> {
    let root = read_harmony_note(element.child("root")?, "root-step", "root-alter")?;
    let bass = element
        .child("bass")
        .and_then(|bass| read_harmony_note(bass, "bass-step", "bass-alter"));
    let kind_element = element.child("kind");
    let kind = kind_element
        .and_then(Element::text)
        .and_then(chord_kind_from_musicxml)
        .unwrap_or(ChordKind::Other);
    let text = kind_element
        .and_then(|kind| kind.attribute("text"))
        .map(str::to_owned);
    let degrees = element.children("degree").filter_map(read_degree).collect();
    Some(Harmony {
        root,
        kind,
        text,
        bass,
        degrees,
    })
}

/// A `<root>` or `<bass>`'s step and alteration, the two spelled identically
/// apart from their child element names.
fn read_harmony_note(element: &Element, step: &str, alter: &str) -> Option<HarmonyNote> {
    let step = Step::parse(element.child_text(step)?)?;
    // `root-alter`/`bass-alter` is a decimal, same as a note's `<alter>`, but
    // `HarmonyNote` counts semitones rather than the quarter-tones a pitch
    // does, so a microtonal value rounds to the nearest semitone instead of
    // being doubled first.
    let alter = element
        .child_text(alter)
        .and_then(|text| text.parse::<f64>().ok())
        .map_or(0, |value| value.round() as i8);
    Some(HarmonyNote { step, alter })
}

/// Every chord kind and the `<kind>` value it is spelled as, in MusicXML's
/// order.
const CHORD_KINDS: [(ChordKind, &str); 33] = [
    (ChordKind::Major, "major"),
    (ChordKind::Minor, "minor"),
    (ChordKind::Augmented, "augmented"),
    (ChordKind::Diminished, "diminished"),
    (ChordKind::Dominant, "dominant"),
    (ChordKind::MajorSeventh, "major-seventh"),
    (ChordKind::MinorSeventh, "minor-seventh"),
    (ChordKind::DiminishedSeventh, "diminished-seventh"),
    (ChordKind::AugmentedSeventh, "augmented-seventh"),
    (ChordKind::HalfDiminished, "half-diminished"),
    (ChordKind::MajorMinor, "major-minor"),
    (ChordKind::MajorSixth, "major-sixth"),
    (ChordKind::MinorSixth, "minor-sixth"),
    (ChordKind::DominantNinth, "dominant-ninth"),
    (ChordKind::MajorNinth, "major-ninth"),
    (ChordKind::MinorNinth, "minor-ninth"),
    (ChordKind::Dominant11th, "dominant-11th"),
    (ChordKind::Major11th, "major-11th"),
    (ChordKind::Minor11th, "minor-11th"),
    (ChordKind::Dominant13th, "dominant-13th"),
    (ChordKind::Major13th, "major-13th"),
    (ChordKind::Minor13th, "minor-13th"),
    (ChordKind::SuspendedSecond, "suspended-second"),
    (ChordKind::SuspendedFourth, "suspended-fourth"),
    (ChordKind::Neapolitan, "Neapolitan"),
    (ChordKind::Italian, "Italian"),
    (ChordKind::French, "French"),
    (ChordKind::German, "German"),
    (ChordKind::Pedal, "pedal"),
    (ChordKind::Power, "power"),
    (ChordKind::Tristan, "Tristan"),
    (ChordKind::Other, "other"),
    (ChordKind::None, "none"),
];

/// The chord kind a MusicXML `<kind>` value names, or `None` when the source
/// wrote something this model does not recognise.
pub(crate) fn chord_kind_from_musicxml(text: &str) -> Option<ChordKind> {
    CHORD_KINDS
        .iter()
        .find(|(_, name)| *name == text)
        .map(|(kind, _)| *kind)
}

/// The `<kind>` value a chord kind is written as.
///
/// An exhaustive match, so a variant added to the model without an entry in
/// [`CHORD_KINDS`] fails to compile here rather than panicking at runtime.
pub(crate) fn chord_kind_musicxml_name(kind: ChordKind) -> &'static str {
    match kind {
        ChordKind::Major => "major",
        ChordKind::Minor => "minor",
        ChordKind::Augmented => "augmented",
        ChordKind::Diminished => "diminished",
        ChordKind::Dominant => "dominant",
        ChordKind::MajorSeventh => "major-seventh",
        ChordKind::MinorSeventh => "minor-seventh",
        ChordKind::DiminishedSeventh => "diminished-seventh",
        ChordKind::AugmentedSeventh => "augmented-seventh",
        ChordKind::HalfDiminished => "half-diminished",
        ChordKind::MajorMinor => "major-minor",
        ChordKind::MajorSixth => "major-sixth",
        ChordKind::MinorSixth => "minor-sixth",
        ChordKind::DominantNinth => "dominant-ninth",
        ChordKind::MajorNinth => "major-ninth",
        ChordKind::MinorNinth => "minor-ninth",
        ChordKind::Dominant11th => "dominant-11th",
        ChordKind::Major11th => "major-11th",
        ChordKind::Minor11th => "minor-11th",
        ChordKind::Dominant13th => "dominant-13th",
        ChordKind::Major13th => "major-13th",
        ChordKind::Minor13th => "minor-13th",
        ChordKind::SuspendedSecond => "suspended-second",
        ChordKind::SuspendedFourth => "suspended-fourth",
        ChordKind::Neapolitan => "Neapolitan",
        ChordKind::Italian => "Italian",
        ChordKind::French => "French",
        ChordKind::German => "German",
        ChordKind::Pedal => "pedal",
        ChordKind::Power => "power",
        ChordKind::Tristan => "Tristan",
        ChordKind::Other => "other",
        ChordKind::None => "none",
    }
}

/// One `<degree>`, or `None` when its value or type cannot be read — the two
/// fields a degree means nothing without.
fn read_degree(element: &Element) -> Option<Degree> {
    let value = element.child_text("degree-value")?.parse().ok()?;
    let alter = element
        .child_text("degree-alter")
        .and_then(|text| text.parse::<f64>().ok())
        .map_or(0, |value| value.round() as i8);
    let kind = match element.child_text("degree-type")? {
        "add" => DegreeKind::Add,
        "alter" => DegreeKind::Alter,
        "subtract" => DegreeKind::Subtract,
        _ => return None,
    };
    Some(Degree {
        value,
        alter,
        kind,
        printed: element.attribute("print-object") != Some("no"),
    })
}

/// The directions one `<direction>` carries, each with the part of its shift
/// that came from `relative-x`.
///
/// A single element may hold several `<direction-type>` children, and only the
/// kinds the model describes are kept; a mark the model has no kind for, such
/// as a bracket, passes through unread rather than stopping the import.
///
/// `source_x` is the source's x for the moment the direction falls on, which a
/// `default-x` is read against (see `read_shift`).
fn read_directions(element: &Element, source_x: Option<f64>) -> Vec<(Direction, i32)> {
    let placement = match element.attribute("placement") {
        Some("above") => Some(Placement::Above),
        Some("below") => Some(Placement::Below),
        _ => None,
    };
    let mut directions = Vec::new();
    for group in element.children("direction-type") {
        // Finale splits one line of words across several `<words>` runs to
        // change font partway through; they are one direction, not several.
        let mut words = Vec::new();
        for item in &group.children {
            match item.name.as_str() {
                "dynamics" => {
                    let text = read_dynamics_text(item);
                    if !text.is_empty() {
                        let (shift, relative) = read_shift(item, source_x);
                        directions.push((
                            Direction {
                                kind: DirectionKind::Dynamic(text),
                                placement,
                                source_height: read_source_height(item),
                                offset: Beats::from_integer(0),
                                shift,
                                align: read_align(item),
                            },
                            relative,
                        ));
                    }
                }
                "wedge" => {
                    let number = item
                        .attribute("number")
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(1);
                    // `continue` marks a hairpin carrying on across a system
                    // break, which the engraver works out for itself.
                    let kind = match item.attribute("type") {
                        Some("crescendo") => DirectionKind::HairpinStart {
                            number,
                            shape: Hairpin::Crescendo,
                        },
                        Some("diminuendo") => DirectionKind::HairpinStart {
                            number,
                            shape: Hairpin::Diminuendo,
                        },
                        Some("stop") => DirectionKind::HairpinStop { number },
                        _ => continue,
                    };
                    let (shift, relative) = read_shift(item, source_x);
                    directions.push((
                        Direction {
                            kind,
                            placement,
                            source_height: None,
                            offset: Beats::from_integer(0),
                            shift,
                            align: None,
                        },
                        relative,
                    ));
                }
                "dashes" => {
                    let number = item
                        .attribute("number")
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(1);
                    // `continue` marks a line carrying on across a system
                    // break, which the engraver works out for itself.
                    let kind = match item.attribute("type") {
                        Some("start") => DirectionKind::DashesStart { number },
                        Some("stop") => DirectionKind::DashesStop { number },
                        _ => continue,
                    };
                    let (shift, relative) = read_shift(item, source_x);
                    directions.push((
                        Direction {
                            kind,
                            placement,
                            source_height: None,
                            offset: Beats::from_integer(0),
                            shift,
                            align: None,
                        },
                        relative,
                    ));
                }
                "bracket" => {
                    let number = item
                        .attribute("number")
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(1);
                    // `both` and `arrow` have no turned end to draw, so they
                    // read as a plain end, as an absent `line-end` does.
                    let end = match item.attribute("line-end") {
                        Some("up") => LineEnd::Up,
                        Some("down") => LineEnd::Down,
                        _ => LineEnd::None,
                    };
                    // `continue` marks a line carrying on across a system
                    // break, which the engraver works out for itself.
                    let kind = match item.attribute("type") {
                        Some("start") => DirectionKind::BracketStart {
                            number,
                            end,
                            dashed: is_dashed(item),
                        },
                        Some("stop") => DirectionKind::BracketStop { number, end },
                        _ => continue,
                    };
                    let (shift, relative) = read_shift(item, source_x);
                    directions.push((
                        Direction {
                            kind,
                            placement,
                            // Each end's own height: a source that slants the
                            // line writes a different one on its stop.
                            source_height: read_source_height(item),
                            offset: Beats::from_integer(0),
                            shift,
                            align: None,
                        },
                        relative,
                    ));
                }
                "pedal" => {
                    // `continue` says the pedal is still down, which the
                    // engraver knows from the mark that put it down.
                    let kind = match item.attribute("type") {
                        // `resume` picks a pedal up again after a
                        // `discontinue`, which is read as the pedal lifting,
                        // so it reads as the pedal going down.
                        Some("start") | Some("sostenuto") | Some("resume") => {
                            DirectionKind::PedalDown {
                                line: item.attribute("line") == Some("yes"),
                            }
                        }
                        Some("stop") | Some("discontinue") => DirectionKind::PedalUp,
                        Some("change") => DirectionKind::PedalChange,
                        _ => continue,
                    };
                    let (shift, relative) = read_shift(item, source_x);
                    directions.push((
                        Direction {
                            kind,
                            placement,
                            source_height: None,
                            offset: Beats::from_integer(0),
                            shift,
                            align: None,
                        },
                        relative,
                    ));
                }
                // A `smufl` attribute names a variant glyph, which the model
                // does not hold; the standard sign is drawn.
                "segno" | "coda" => {
                    let kind = if item.name == "segno" {
                        DirectionKind::Segno
                    } else {
                        DirectionKind::Coda
                    };
                    let (shift, relative) = read_shift(item, source_x);
                    directions.push((
                        Direction {
                            kind,
                            placement,
                            source_height: read_source_height(item),
                            offset: Beats::from_integer(0),
                            shift,
                            align: read_align(item),
                        },
                        relative,
                    ));
                }
                "metronome" => {
                    if let Some(kind) = read_metronome(item) {
                        let (shift, relative) = read_shift(item, source_x);
                        directions.push((
                            Direction {
                                kind,
                                placement,
                                source_height: read_source_height(item),
                                offset: Beats::from_integer(0),
                                shift,
                                align: read_align(item),
                            },
                            relative,
                        ));
                    }
                }
                "rehearsal" => {
                    if let Some(text) = item.text() {
                        let (shift, relative) = read_shift(item, source_x);
                        directions.push((
                            Direction {
                                kind: DirectionKind::Rehearsal {
                                    text: text.to_owned(),
                                    enclosure: match item.attribute("enclosure") {
                                        Some("none") => Enclosure::None,
                                        Some("circle" | "oval") => Enclosure::Circle,
                                        _ => Enclosure::Rectangle,
                                    },
                                },
                                placement,
                                source_height: read_source_height(item),
                                offset: Beats::from_integer(0),
                                shift,
                                align: read_align(item),
                            },
                            relative,
                        ));
                    }
                }
                "words" => words.push(item),
                _ => {}
            }
        }
        let texts: Vec<&str> = words.iter().filter_map(|item| item.text()).collect();
        if let Some(text) = (!texts.is_empty()).then(|| texts.join(" ")) {
            // Style comes from the first run that actually has text: an empty
            // run carries no font of its own worth reading.
            let styled = words.iter().find(|item| item.text().is_some());
            let (shift, relative) = styled.map_or((0, 0), |item| read_shift(item, source_x));
            let kind = match spelled_dynamic(&words) {
                Some(dynamic) => DirectionKind::Dynamic(format!("{SPELLED}{dynamic}")),
                None => DirectionKind::Words {
                    text,
                    italic: styled
                        .is_some_and(|item| item.attribute("font-style") == Some("italic")),
                    bold: styled.is_some_and(|item| is_bold(item.attribute("font-weight"))),
                    size: styled.and_then(|item| read_words_size(item)),
                },
            };
            directions.push((
                Direction {
                    kind,
                    placement,
                    source_height: styled.and_then(|item| read_source_height(item)),
                    offset: Beats::from_integer(0),
                    shift,
                    align: styled.and_then(|item| read_align(item)),
                },
                relative,
            ));
        }
    }
    directions
}

/// Marks the text of a dynamic read from glyphs until its bar is read, when
/// [`merge_spelled_dynamics`] takes it off. No XML text can hold it.
const SPELLED: char = '\0';

/// How far apart, in tenths of a staff space, the source can draw two marks of
/// one dynamic for them to lie on each other.
const SAME_SPOT: f64 = 20.0;

/// The dynamic that the runs of a `<words>` print, where some of them hold
/// only a music font's dynamic letters, which is how MuseScore writes a
/// dynamic typed into a text. The other runs stand beside it. A bold run makes
/// the line a heading, which a dynamic cannot hold.
fn spelled_dynamic(words: &[&Element]) -> Option<String> {
    let mut parts: Vec<(bool, String)> = Vec::new();
    for item in words {
        let Some(text) = item.text() else { continue };
        if is_bold(item.attribute("font-weight")) {
            return None;
        }
        match text
            .chars()
            .map(smufl_dynamic_letters)
            .collect::<Option<String>>()
        {
            Some(letters) => match parts.last_mut() {
                Some((true, run)) => run.push_str(&letters),
                _ => parts.push((true, letters)),
            },
            None => parts.push((false, text.to_owned())),
        }
    }
    let spelled = parts.iter().any(|(glyphs, _)| *glyphs)
        && parts
            .iter()
            .all(|(glyphs, run)| !glyphs || is_dynamic_name(run));
    spelled.then(|| {
        let runs: Vec<String> = parts.into_iter().map(|(_, run)| run).collect();
        runs.join(" ")
    })
}

/// Makes one mark of a dynamic read from glyphs and a `<dynamics>` that stands
/// for the same place.
///
/// MuseScore writes a dynamic typed into a text beside a `<dynamics>` it does
/// not print, so at one moment the glyphs are what its page shows, whatever
/// the letters. Where the text was moved sideways onto the same dynamic of a
/// later note, the two lie on each other too; that note is when it sounds.
fn merge_spelled_dynamics(
    measure: &mut StaffMeasure,
    time: &TimeSignature,
    source: &SourceColumns,
) {
    struct Found {
        voice: usize,
        event: usize,
        index: usize,
        moment: Beats,
        below: bool,
        x: Option<f64>,
        spelled: bool,
        text: String,
    }
    let mut found = Vec::new();
    for (voice, held) in measure.voices.iter().enumerate() {
        let mut onset = Beats::from_integer(0);
        for (event, held) in held.events.iter().enumerate() {
            for (index, direction) in held.directions().iter().enumerate() {
                if let DirectionKind::Dynamic(text) = &direction.kind {
                    let moment = onset + direction.offset;
                    found.push(Found {
                        voice,
                        event,
                        index,
                        moment,
                        below: direction.placement != Some(Placement::Above),
                        x: source.x_at(moment).map(|x| x + f64::from(direction.shift)),
                        spelled: text.starts_with(SPELLED),
                        text: text.trim_start_matches(SPELLED).to_owned(),
                    });
                }
            }
            onset += held.whole_notes(time);
        }
    }
    if !found.iter().any(|mark| mark.spelled) {
        return;
    }

    let letters = |text: &str| {
        text.split_whitespace()
            .find(|word| is_dynamic_name(word))
            .map(str::to_owned)
    };
    let mut gone = vec![false; found.len()];
    for at in 0..found.len() {
        if !found[at].spelled {
            continue;
        }
        let other = |mark: usize| !found[mark].spelled && found[mark].below == found[at].below;
        let together: Vec<usize> = (0..found.len())
            .filter(|&mark| other(mark) && found[mark].moment == found[at].moment)
            .collect();
        if !together.is_empty() {
            for mark in together {
                gone[mark] = true;
            }
            continue;
        }
        let covered = (0..found.len()).find(|&mark| {
            other(mark)
                && !gone[mark]
                && letters(&found[mark].text) == letters(&found[at].text)
                && found[mark]
                    .x
                    .zip(found[at].x)
                    .is_some_and(|(one, two)| (one - two).abs() <= SAME_SPOT)
        });
        if let Some(mark) = covered {
            found[mark].text = found[at].text.clone();
            gone[at] = true;
        }
    }

    // From the last, so that a removal leaves the earlier places as they were.
    for (mark, gone) in found.into_iter().zip(gone).rev() {
        let directions = event_directions_mut(&mut measure.voices[mark.voice].events[mark.event]);
        if gone {
            directions.remove(mark.index);
        } else {
            directions[mark.index].kind = DirectionKind::Dynamic(mark.text);
        }
    }
}

/// The point size a `<words>` run was set at, in hundredths of a point.
///
/// A keyword size (`large`) has no number to keep. A number outside 1-100 pt
/// is more likely a unit mistake than a size to reproduce.
fn read_words_size(element: &Element) -> Option<u16> {
    let points: f64 = element.attribute("font-size")?.trim().parse().ok()?;
    (points.is_finite() && (1.0..=100.0).contains(&points)).then(|| (points * 100.0).round() as u16)
}

/// A `<metronome>` of the form `beat-unit`, any `beat-unit-dot`s, `per-minute`.
///
/// Any other form (a metric modulation, a list of `metronome-note`s) is
/// dropped: the model holds a note value and a rate, and a mark drawn from
/// half of a modulation would say something else.
fn read_metronome(element: &Element) -> Option<DirectionKind> {
    let mut children = element.children_all();
    let beat = NoteValue::parse(
        children
            .next()
            .filter(|first| first.name() == "beat-unit")?
            .text()?,
    )?;
    let mut dots = 0u8;
    let mut per_minute = None;
    for child in children {
        match child.name() {
            "beat-unit-dot" if per_minute.is_none() => dots = dots.saturating_add(1),
            "per-minute" if per_minute.is_none() => per_minute = Some(child.text()?),
            _ => return None,
        }
    }
    let per_minute = per_minute?;
    // An exporter that computes the rate from a tick count writes
    // "115.00002875000719" for 115.
    let per_minute = match per_minute.parse::<f64>() {
        Ok(rate) if (rate - rate.round()).abs() < 0.001 => (rate.round() as i64).to_string(),
        _ => per_minute.to_owned(),
    };
    Some(DirectionKind::Metronome {
        beat,
        dots,
        per_minute,
        parentheses: element.attribute("parentheses") == Some("yes"),
    })
}

/// The height a direction element was drawn at, in tenths of a staff space
/// above the top line (MusicXML's `default-y`).
///
/// A value beyond 100 staff spaces is a unit mistake, not a position.
fn read_source_height(element: &Element) -> Option<i32> {
    read_tenths(element, "default-y").map(|tenths| tenths.round() as i32)
}

/// A position attribute in tenths of a staff space, if it is a plain number
/// within 100 staff spaces: anything larger is a unit mistake, not a position.
fn read_tenths(element: &Element, attribute: &str) -> Option<f64> {
    let tenths: f64 = element.attribute(attribute)?.parse().ok()?;
    (tenths.is_finite() && tenths.abs() <= 1000.0).then_some(tenths)
}

/// How far the source moved a direction sideways from where its moment falls,
/// in tenths, and the part of that which is `relative-x` alone.
///
/// A `default-x` is read against `source_x`, the source's own x for the same
/// moment, and not as a place on the page: Otofu spaces the bar its own way,
/// so only the distance from the notes around it carries over. Without a
/// `source_x` to measure from, a `default-x` says nothing.
fn read_shift(element: &Element, source_x: Option<f64>) -> (i32, i32) {
    let relative = read_tenths(element, "relative-x").unwrap_or(0.0);
    let from_default = read_tenths(element, "default-x")
        .zip(source_x)
        .map_or(0.0, |(default, source)| default - source);
    (
        (relative + from_default).round() as i32,
        relative.round() as i32,
    )
}

/// `halign`, for the marks whose box has an edge to align.
fn read_align(element: &Element) -> Option<DirectionAlign> {
    match element.attribute("halign") {
        Some("left") => Some(DirectionAlign::Left),
        Some("center") => Some(DirectionAlign::Center),
        Some("right") => Some(DirectionAlign::Right),
        _ => None,
    }
}

/// A dynamic mark's text, spelled out from `<dynamics>`'s children.
///
/// The mark is the name of the child element, except for `other-dynamics`,
/// which spells it out as text.
fn read_dynamics_text(dynamics: &Element) -> String {
    let mut text = String::new();
    for mark in &dynamics.children {
        match mark.name.as_str() {
            "other-dynamics" => text.push_str(mark.text().unwrap_or_default()),
            name => text.push_str(name),
        }
    }
    text
}

/// `<notations><dynamics>`: a dynamic mark written under the note itself
/// rather than as a `<direction>` beside it.
fn read_notation_dynamics(element: &Element) -> Vec<Direction> {
    let mut directions = Vec::new();
    for notations in element.children("notations") {
        for item in notations.children("dynamics") {
            let text = read_dynamics_text(item);
            if !text.is_empty() {
                directions.push(Direction {
                    kind: DirectionKind::Dynamic(text),
                    placement: match item.attribute("placement") {
                        Some("above") => Some(Placement::Above),
                        Some("below") => Some(Placement::Below),
                        _ => None,
                    },
                    source_height: read_source_height(item),
                    offset: Beats::from_integer(0),
                    // A mark under its note is placed against the note itself,
                    // so its `default-x` is already a distance from it.
                    shift: read_shift(item, Some(0.0)).0,
                    align: read_align(item),
                });
            }
        }
    }
    directions
}

/// The articulation marks attached to one note.
///
/// The order the source lists them in is kept: it is what decides which mark
/// sits closest to the notehead.
fn read_articulations(element: &Element) -> Vec<Articulation> {
    let mut marks = Vec::new();
    for notations in element.children("notations") {
        // A player's sign, such as a bowing, is written in `<technical>`, but
        // the model keeps it beside the other marks in the order the source
        // lists them.
        for group in notations
            .children
            .iter()
            .filter(|group| matches!(group.name.as_str(), "articulations" | "technical"))
        {
            for mark in &group.children {
                let articulation = match mark.name.as_str() {
                    "up-bow" => Articulation::UpBow,
                    "down-bow" => Articulation::DownBow,
                    "staccato" => Articulation::Staccato,
                    "staccatissimo" => Articulation::Staccatissimo,
                    "accent" => Articulation::Accent,
                    "strong-accent" => Articulation::Marcato,
                    "tenuto" => Articulation::Tenuto,
                    "spiccato" => Articulation::Spiccato,
                    "soft-accent" => Articulation::SoftAccent,
                    "stress" => Articulation::Stress,
                    "unstress" => Articulation::Unstress,
                    "scoop" => Articulation::Scoop,
                    "plop" => Articulation::Plop,
                    "doit" => Articulation::Doit(read_line_length(mark)),
                    "falloff" => Articulation::Falloff(read_line_length(mark)),
                    // The circle, which the note as it is stopped or touched
                    // does not take: there a diamond head says it.
                    "harmonic"
                        if mark.attribute("print-object") != Some("no")
                            && mark.child("base-pitch").is_none()
                            && mark.child("touching-pitch").is_none() =>
                    {
                        Articulation::Harmonic
                    }
                    "open-string" => Articulation::OpenString,
                    "thumb-position" => Articulation::ThumbPosition,
                    "snap-pizzicato" => Articulation::SnapPizzicato,
                    "fingernails" => Articulation::Fingernails,
                    "stopped" => Articulation::Stopped,
                    "half-muted" => Articulation::HalfStopped,
                    "open" => Articulation::Open,
                    "double-tongue" => Articulation::DoubleTongue,
                    "triple-tongue" => Articulation::TripleTongue,
                    // The dot nearest the head is tenuto's, so it is pushed
                    // last.
                    "detached-legato" => {
                        marks.push(Articulation::Staccato);
                        Articulation::Tenuto
                    }
                    // Empty content is the comma, MusicXML's default, and so
                    // is any value the model has no shape for.
                    "breath-mark" => Articulation::BreathMark(match mark.text() {
                        Some("tick") => BreathShape::Tick,
                        Some("upbow") => BreathShape::UpBow,
                        Some("salzedo") => BreathShape::Salzedo,
                        _ => BreathShape::Comma,
                    }),
                    "caesura" => Articulation::Caesura(match mark.text() {
                        Some("thick") => CaesuraShape::Thick,
                        Some("short") => CaesuraShape::Short,
                        Some("curved") => CaesuraShape::Curved,
                        Some("single") => CaesuraShape::Single,
                        _ => CaesuraShape::Normal,
                    }),
                    _ => continue,
                };
                marks.push(articulation);
            }
        }
    }
    marks
}

/// How long a doit or falloff is. A file that does not say, or says what
/// MusicXML does not have, gets the short curve.
fn read_line_length(mark: &Element) -> SlideLength {
    match mark.attribute("line-length") {
        Some("medium") => SlideLength::Medium,
        Some("long") => SlideLength::Long,
        _ => SlideLength::Short,
    }
}

/// Whether a note or rest is drawn at cue size, and whether it still sounds.
///
/// MusicXML writes cue size two ways: `<cue/>`, a cue note that does not
/// sound, and `<type size="cue">`, a sounding note drawn small. An explicit
/// `size` decides the drawn size, so `size="full"` beside `<cue/>` stays full
/// size, as the program that wrote it draws it. `sounds` is true only for the
/// second form, which is what writing the score out again needs.
fn read_cue(element: &Element) -> (bool, bool) {
    let size = element
        .child("type")
        .and_then(|kind| kind.attribute("size"));
    let cue_element = element.child("cue").is_some();
    let cue = match size {
        Some(size) => size == "cue",
        None => cue_element,
    };
    (cue, size == Some("cue") && !cue_element)
}

/// The fermata over one note or rest, from `<notations><fermata>`.
///
/// Only the first `<fermata>` is read: the schema allows more than one (an
/// exporter writing both an upright and an inverted copy), and the model
/// keeps a single fermata per event.
fn read_fermata(element: &Element) -> Option<Fermata> {
    let fermata = element
        .children("notations")
        .find_map(|notations| notations.child("fermata"))?;
    // MusicXML's default `type` is upright, so an absent or unrecognised one
    // reads as `Above` rather than leaving the placement open.
    let placement = match fermata.attribute("type") {
        Some("inverted") => Placement::Below,
        _ => Placement::Above,
    };
    let shape = match fermata.text().unwrap_or_default() {
        "angled" => FermataShape::Short,
        "square" => FermataShape::Long,
        "double-angled" => FermataShape::VeryShort,
        "double-square" => FermataShape::VeryLong,
        _ => FermataShape::Normal,
    };
    Some(Fermata {
        shape,
        placement: Some(placement),
    })
}

/// How a note rolls its chord, from `notations/arpeggiate` or
/// `notations/non-arpeggiate`.
///
/// The two are mutually exclusive per note in practice, but nothing in the
/// schema forbids both; whichever comes first in document order is read, as
/// the merge into a chord's marks also picks the first head that carries one.
/// `number`, which MusicXML uses to pair a roll across staves, has no
/// instance in the samples that actually pairs two chords, so it is ignored.
fn read_arpeggio(element: &Element) -> Option<Arpeggio> {
    let mark = element.children("notations").find_map(|notations| {
        notations
            .children_all()
            .find(|child| matches!(child.name(), "arpeggiate" | "non-arpeggiate"))
    })?;
    Some(match mark.name() {
        "non-arpeggiate" => Arpeggio::Together,
        _ => Arpeggio::Rolled {
            direction: match mark.attribute("direction") {
                Some("up") => Some(RollDirection::Up),
                Some("down") => Some(RollDirection::Down),
                _ => None,
            },
        },
    })
}

/// The `<tremolo>` of a note's `notations/ornaments`, if it has one.
fn tremolo_element(element: &Element) -> Option<&Element> {
    element.children("notations").find_map(|notations| {
        notations
            .children("ornaments")
            .find_map(|ornaments| ornaments.child("tremolo"))
    })
}

/// A tremolo mark, from `notations/ornaments/tremolo`.
///
/// `type` absent or `single` is a single-note tremolo. `start` opens a
/// two-chord (measured) tremolo, read onto the chord that carries it; the
/// second chord's own mark carries none of its own, since
/// `Voice::tremolo_partner` finds it from the first chord's flag alone, so
/// `stop` reads as no tremolo here. `unmeasured` (a buzz roll) has no stroke
/// count to keep and is simply not a mark this model can express.
fn read_tremolo(element: &Element) -> Option<Tremolo> {
    let tremolo = tremolo_element(element)?;
    // MusicXML's default stroke count is 3; anything past 5 is clamped, as
    // the engraver would clamp it anyway.
    let strokes = match tremolo.text() {
        None => 3,
        Some(text) => match text.parse::<u32>() {
            Ok(0) | Err(_) => return None,
            Ok(count) => count.min(5) as u8,
        },
    };
    match tremolo.attribute("type") {
        None | Some("single") => Some(Tremolo::single(strokes)),
        Some("start") => Some(Tremolo::alternating(strokes)),
        _ => None,
    }
}

/// Whether `element` opens or closes a two-chord tremolo
/// (`notations/ornaments/tremolo` with `type` `start` or `stop`).
///
/// Such a note is not expected to carry a `<tuplet>` of its own — the pair
/// draws no bracket — but nothing in the schema forbids an exporter writing
/// one alongside the 2:1 `<time-modification>`, so any tuplet boundary on
/// this note is cleared rather than trusted.
fn is_tremolo_pair_boundary(element: &Element) -> bool {
    matches!(
        tremolo_element(element).and_then(|tremolo| tremolo.attribute("type")),
        Some("start") | Some("stop")
    )
}

/// The ornament kind one `<ornaments>` child element spells, if it is one
/// this model draws.
///
/// `vertical-turn`, `inverted-vertical-turn`, `shake`, `schleifer`, `haydn`
/// and `other-ornament` are left unrecognised: they need a placement rule
/// this model does not have yet. `tremolo` and `wavy-line` are read
/// elsewhere — a tremolo mark by [`read_tremolo`], a wavy line as a spanner
/// by [`read_wavy_lines`], since neither is a single-chord [`Ornament`].
/// `long`, `approach` and `departure` on a mordent are not distinguished:
/// the plain mark is read regardless.
fn ornament_kind(element: &Element) -> Option<OrnamentKind> {
    Some(match element.name() {
        "trill-mark" => OrnamentKind::Trill,
        "mordent" => OrnamentKind::Mordent,
        "inverted-mordent" => OrnamentKind::InvertedMordent,
        "turn" => {
            if element.attribute("slash") == Some("yes") {
                OrnamentKind::SlashedTurn
            } else {
                OrnamentKind::Turn
            }
        }
        "inverted-turn" => OrnamentKind::InvertedTurn,
        "delayed-turn" => OrnamentKind::DelayedTurn,
        "delayed-inverted-turn" => OrnamentKind::DelayedInvertedTurn,
        _ => return None,
    })
}

/// The first supported ornament of a note, from `notations/ornaments/*`,
/// with the accidental marks that follow it.
///
/// The schema groups each `<ornaments>` child as `(ornament,
/// accidental-mark*)*`: an accidental mark belongs to whichever ornament
/// element precedes it, so a run of marks is only kept once the chosen
/// ornament has been seen, and stops at the next ornament element (chosen
/// or not) in the same group. Only the first recognised ornament in
/// document order — across every `<notations>` and every `<ornaments>`
/// group — is read; nothing later can override it.
fn read_ornament(element: &Element) -> Option<Ornament> {
    for notations in element.children("notations") {
        for group in notations.children("ornaments") {
            let mut chosen = None;
            let mut marks: Vec<&Element> = Vec::new();
            for child in group.children_all() {
                if child.name() == "accidental-mark" {
                    if chosen.is_some() {
                        marks.push(child);
                    }
                    continue;
                }
                if chosen.is_some() {
                    // A later ornament element closes the run of marks that
                    // belongs to the one already chosen.
                    break;
                }
                if let Some(kind) = ornament_kind(child) {
                    chosen = Some((kind, child));
                }
                // An unsupported ornament element (a vertical turn, a
                // shake, ...) is passed over; a supported one may still
                // follow it in the same group.
            }
            let Some((kind, ornament_element)) = chosen else {
                continue;
            };
            let placement = match ornament_element.attribute("placement") {
                Some("above") => Some(Placement::Above),
                Some("below") => Some(Placement::Below),
                _ => None,
            };
            let ornament_y = ornament_element
                .attribute("default-y")
                .and_then(|y| y.parse::<f32>().ok());
            let mut accidental_above = None;
            let mut accidental_below = None;
            for mark in marks {
                let Some(accidental) = mark.text().and_then(parse_accidental) else {
                    continue;
                };
                let below = match mark.attribute("placement") {
                    Some("above") => false,
                    Some("below") => true,
                    // Absent placement: the lower auxiliary's accidental sits
                    // closer to the note, so a smaller `default-y` than the
                    // ornament's own puts the mark below it.
                    _ => match (
                        mark.attribute("default-y")
                            .and_then(|y| y.parse::<f32>().ok()),
                        ornament_y,
                    ) {
                        (Some(mark_y), Some(orn_y)) => mark_y < orn_y,
                        _ => false,
                    },
                };
                // The first mark on a side wins; a schema-valid file does not
                // write two, but nothing enforces it.
                if below {
                    accidental_below.get_or_insert(accidental);
                } else {
                    accidental_above.get_or_insert(accidental);
                }
            }
            return Some(Ornament {
                kind,
                placement,
                accidental_above,
                accidental_below,
            });
        }
    }
    None
}

/// Whether a line's `line-type` asks for dashes. A dotted line is drawn as a
/// dashed one, which is nearer to it than a solid one.
fn is_dashed(element: &Element) -> bool {
    matches!(element.attribute("line-type"), Some("dashed" | "dotted"))
}

/// The slur ends attached to one note.
///
/// `continue` carries no geometry of its own — the curve already spans the
/// notes between its ends — so only starts and stops are kept.
fn read_slurs(element: &Element, at: Place) -> Vec<SpannerEnd> {
    let mut ends = Vec::new();
    for notations in element.children("notations") {
        for slur in notations.children("slur") {
            let starts = match slur.attribute("type") {
                Some("start") => true,
                Some("stop") => false,
                _ => continue,
            };
            ends.push(SpannerEnd {
                kind: SpannerKind::Slur,
                starts,
                stops: !starts,
                key: EndKey::Number(
                    slur.attribute("number")
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(1),
                ),
                placement: match slur.attribute("placement") {
                    Some("above") => Some(Placement::Above),
                    Some("below") => Some(Placement::Below),
                    _ => None,
                },
                dashed: is_dashed(slur),
                at,
                onset: Beats::from_integer(0),
            });
        }
    }
    ends
}

/// The glissando and slide ends attached to one note.
///
/// A glissando joins two noteheads, so its ends are read per note, as a
/// tie's are, not per chord like a slur's. `<slide>` is the same line with a
/// different default: MusicXML draws a glissando wavy and a slide straight
/// unless `line-type` says otherwise. `continue` carries no geometry, so only starts and stops are kept.
fn read_glissandi(element: &Element, at: Place) -> Vec<SpannerEnd> {
    let mut ends = Vec::new();
    for notations in element.children("notations") {
        for mark in notations.children_all() {
            let default_line = match mark.name() {
                "glissando" => GlissandoLine::Wavy,
                "slide" => GlissandoLine::Straight,
                _ => continue,
            };
            let starts = match mark.attribute("type") {
                Some("start") => true,
                Some("stop") => false,
                _ => continue,
            };
            let line = match mark.attribute("line-type") {
                Some("wavy") => GlissandoLine::Wavy,
                Some("solid") => GlissandoLine::Straight,
                Some("dashed") => GlissandoLine::Dashed,
                Some("dotted") => GlissandoLine::Dotted,
                _ => default_line,
            };
            ends.push(SpannerEnd {
                kind: SpannerKind::Glissando { line },
                starts,
                stops: !starts,
                key: EndKey::Glissando(
                    mark.attribute("number")
                        .and_then(|number| number.parse().ok())
                        .unwrap_or(1),
                ),
                placement: None,
                dashed: false,
                at,
                onset: Beats::from_integer(0),
            });
        }
    }
    ends
}

/// The wavy-line ends a `<note>` marks, from `notations/ornaments/wavy-line`.
///
/// `continue` carries no geometry of its own, like a slur's, so only starts
/// and stops are kept. A start with no `placement` of its own takes the
/// placement of a `trill-mark` in the same `<ornaments>` group, since a
/// source states the mark's side but often not the line's.
fn read_wavy_lines(element: &Element, at: Place) -> Vec<SpannerEnd> {
    let mut ends = Vec::new();
    for notations in element.children("notations") {
        for group in notations.children("ornaments") {
            let trill_mark_placement =
                group
                    .child("trill-mark")
                    .and_then(|mark| match mark.attribute("placement") {
                        Some("above") => Some(Placement::Above),
                        Some("below") => Some(Placement::Below),
                        _ => None,
                    });
            for wavy_line in group.children("wavy-line") {
                let starts = match wavy_line.attribute("type") {
                    Some("start") => true,
                    Some("stop") => false,
                    _ => continue,
                };
                let placement = match wavy_line.attribute("placement") {
                    Some("above") => Some(Placement::Above),
                    Some("below") => Some(Placement::Below),
                    _ if starts => trill_mark_placement,
                    _ => None,
                };
                ends.push(SpannerEnd {
                    kind: SpannerKind::TrillLine,
                    starts,
                    stops: !starts,
                    key: EndKey::Trill(
                        wavy_line
                            .attribute("number")
                            .and_then(|number| number.parse().ok())
                            .unwrap_or(1),
                    ),
                    placement,
                    dashed: false,
                    at,
                    onset: Beats::from_integer(0),
                });
            }
        }
    }
    ends
}

/// Records when the ends just read sound.
fn stamp(ends: &mut [SpannerEnd], onset: Beats) {
    for end in ends {
        end.onset = onset;
    }
}

/// The tie end a `<note>` marks, if it marks one.
///
/// A tie's side is read from the `<tied>` element that opens it (`start` or,
/// for a note in the middle of a tie chain, `continue`); `pair` already
/// prefers the opening end's placement over the closing one's.
fn tie_end(element: &Element, note: &Note, at: Place) -> Option<SpannerEnd> {
    let (starts, stops) = read_ties(element);
    (starts || stops).then_some(SpannerEnd {
        kind: SpannerKind::Tie,
        starts,
        stops,
        key: EndKey::Note(note.placement),
        placement: tie_placement(element),
        dashed: false,
        at,
        onset: Beats::from_integer(0),
    })
}

/// The side stated on the `<tied>` that opens a tie, if the source stated
/// one: `placement`, or failing that `orientation` (`over`/`under` describe
/// the curve's bulge, which is the same side as `above`/`below`). The `<tie>`
/// sound element carries neither.
fn tie_placement(element: &Element) -> Option<Placement> {
    let opens = element
        .children("notations")
        .flat_map(|notations| notations.children("tied"))
        .find(|tied| matches!(tied.attribute("type"), Some("start") | Some("continue")))?;
    match opens.attribute("placement") {
        Some("above") => Some(Placement::Above),
        Some("below") => Some(Placement::Below),
        _ => match opens.attribute("orientation") {
            Some("over") => Some(Placement::Above),
            Some("under") => Some(Placement::Below),
            _ => None,
        },
    }
}

/// The beaming a note spells out, indexed by beam level with the outermost
/// beam first.
///
/// MusicXML numbers the levels rather than listing them, and an exporter may
/// leave one out; a missing level below the deepest one becomes
/// [`BeamAction::Continue`] so that position `n` in the vector is still beam
/// level `n + 1`. A note that spells no beam at all yields an empty vector,
/// which is the common case and leaves the grouping to the engraver.
fn read_beams(element: &Element) -> Vec<BeamAction> {
    // MusicXML limits `number` to the eight beam levels; the bound also keeps a
    // nonsensical number from sizing the vector.
    const MAX_LEVEL: usize = 8;

    let mut actions: [Option<BeamAction>; MAX_LEVEL] = [None; MAX_LEVEL];
    let mut deepest = 0;
    for beam in element.children("beam") {
        // The attribute is required, but a file that omits it can only mean the
        // single outermost beam.
        let level = beam
            .attribute("number")
            .map_or(Some(1), |text| text.parse::<usize>().ok());
        let Some(level) = level.filter(|&level| (1..=MAX_LEVEL).contains(&level)) else {
            continue;
        };
        let Some(action) = beam.text().and_then(parse_beam_action) else {
            continue;
        };
        actions[level - 1] = Some(action);
        deepest = deepest.max(level);
    }
    actions[..deepest]
        .iter()
        .map(|action| action.unwrap_or(BeamAction::Continue))
        .collect()
}

fn parse_beam_action(text: &str) -> Option<BeamAction> {
    Some(match text {
        "begin" => BeamAction::Begin,
        "continue" => BeamAction::Continue,
        "end" => BeamAction::End,
        "forward hook" => BeamAction::ForwardHook,
        "backward hook" => BeamAction::BackwardHook,
        // A future or misspelt value says nothing about how the note is beamed,
        // and is no reason to reject the document.
        _ => return None,
    })
}

fn read_tuplet(element: &Element) -> Option<TupletRatio> {
    let modification = element.child("time-modification")?;
    let actual = modification
        .child_text("actual-notes")?
        .parse::<u16>()
        .ok()?;
    let normal = modification
        .child_text("normal-notes")?
        .parse::<u16>()
        .ok()?;
    if actual == 0 || normal == 0 {
        return None;
    }
    Some(TupletRatio::new(actual, normal))
}

fn read_barline(element: &Element, measures: &mut [StaffMeasure]) {
    // A repeat says what the barline is regardless of the style beside it:
    // sources disagree with themselves here, writing a plain style next to a
    // repeat or leaving the style out altogether.
    let repeat_element = element.child("repeat");
    let repeat = repeat_element.and_then(|repeat| repeat.attribute("direction"));
    let ending = element.child("ending");
    let numbers = ending.map(|ending| read_ending_numbers(ending.attribute("number")));

    if element.attribute("location") == Some("left") {
        let barline = (repeat == Some("forward")).then_some(Barline::RepeatStart);
        // An ending opening without a repeat before it — a second time bar —
        // asks for a bracket and nothing else.
        let start = match ending.and_then(|ending| ending.attribute("type")) {
            Some("start") => numbers,
            _ => None,
        };
        for measure in measures.iter_mut() {
            measure.left_barline = barline;
            measure.ending_start.clone_from(&start);
        }
        return;
    }

    let style = match repeat {
        Some("backward") => Some(Barline::RepeatEnd),
        _ => match element.child_text("bar-style") {
            Some("light-light") => Some(Barline::Double),
            Some("light-heavy") => Some(Barline::Final),
            Some("none") => Some(Barline::None),
            _ => None,
        },
    };
    let stop = match ending.and_then(|ending| ending.attribute("type")) {
        Some("stop") => Some(EndingStop::Hooked),
        // A last time is simply no longer under the bracket, so the bracket is
        // left open rather than closed off.
        Some("discontinue") => Some(EndingStop::Open),
        _ => None,
    };
    // Only a backward repeat is played a number of times; the attribute means
    // nothing beside a forward one, and a source that writes it there is
    // saying nothing.
    let times = repeat_element
        .filter(|_| repeat == Some("backward"))
        .and_then(|repeat| repeat.attribute("times"))
        .and_then(|times| times.trim().parse().ok());

    for measure in measures.iter_mut() {
        if let Some(style) = style {
            measure.right_barline = style;
        }
        measure.ending_stop = stop;
        measure.repeat_times = times;
    }
}

/// The numbers an ending is taken on, which the source writes as a list.
fn read_ending_numbers(text: Option<&str>) -> Vec<u8> {
    text.unwrap_or_default()
        .split(',')
        .filter_map(|number| number.trim().parse().ok())
        .collect()
}

/// The syllables sung on one note, one per verse.
///
/// A syllable spelt out of several parts joined by elisions is read as one
/// piece of text: they fall on the same note, so nothing separates them on the
/// page but the character written between them.
fn read_lyrics(element: &Element) -> Vec<Lyric> {
    let mut lyrics = Vec::new();
    for (index, lyric) in element.children("lyric").enumerate() {
        let number = lyric
            .attribute("number")
            .and_then(|number| number.parse().ok())
            .unwrap_or(index as u8 + 1);
        let mut text = String::new();
        let mut syllabic = Syllabic::Single;
        let mut first = true;
        for child in lyric.children_all() {
            match child.name() {
                "syllabic" => {
                    let read = match child.text() {
                        Some("begin") => Syllabic::Begin,
                        Some("middle") => Syllabic::Middle,
                        Some("end") => Syllabic::End,
                        _ => Syllabic::Single,
                    };
                    // The first part says where the whole syllable starts and
                    // the last where it finishes; between them it runs on.
                    syllabic = match (first, syllabic, read) {
                        (true, _, read) => read,
                        (false, Syllabic::Begin, Syllabic::End) => Syllabic::Middle,
                        (false, Syllabic::Begin | Syllabic::Middle, _) => syllabic,
                        (false, _, read) => read,
                    };
                    first = false;
                }
                "text" => text.push_str(child.text().unwrap_or_default()),
                "elision" => text.push_str(child.text().unwrap_or("\u{2040}")),
                _ => {}
            }
        }
        if text.is_empty() {
            continue;
        }
        lyrics.push(Lyric {
            number,
            text,
            syllabic,
            // `type="stop"` ends a melisma rather than starting one; drawing
            // an extender from there too would run it into the next syllable.
            extend: lyric
                .child("extend")
                .is_some_and(|extend| extend.attribute("type") != Some("stop")),
            align: match lyric.attribute("justify") {
                Some("left") => LyricAlign::Left,
                Some("right") => LyricAlign::Right,
                _ => LyricAlign::Center,
            },
        });
    }
    lyrics.sort_by_key(|lyric| lyric.number);
    lyrics
}

/// Whether a `font-weight` asks for a bold face.
///
/// The attribute is either of the two keywords or a number on the usual scale,
/// which sources use interchangeably.
fn is_bold(weight: Option<&str>) -> bool {
    match weight {
        Some("bold") => true,
        Some(text) => text.parse::<u16>().is_ok_and(|weight| weight >= 600),
        None => false,
    }
}

/// Turns a one-based staff number into an index, defaulting to the first staff.
fn staff_index(text: Option<&str>) -> usize {
    text.and_then(|text| text.parse::<usize>().ok())
        .filter(|&number| number > 0)
        .map_or(0, |number| number - 1)
}

fn voice_number(text: Option<&str>) -> u8 {
    text.and_then(|text| text.parse::<u8>().ok())
        .filter(|&number| number > 0)
        .unwrap_or(1)
}

/// Notes a written beam carries onto another staff, keyed by their ordinal
/// among the bar's `<note>` children (graces counted): the staff whose voice
/// holds the group, and the shift the note is drawn with.
///
/// Walks every voice's level-1 `<beam>` in document order: `begin` opens a
/// group (closing any left open for that voice), `continue`/a hook extend it,
/// `end` extends it and closes it, and a note with no level-1 `<beam>` at all
/// (Finale writes a rest inside a beam this way) neither extends nor closes
/// the group — it belongs to no group, and the group stays open across it. A
/// group still open at the bar's end is closed exactly like one `end` closed:
/// it is finalised here regardless, since nothing distinguishes the two cases
/// once every member is known. Group membership is decided from
/// non-`<chord/>` notes only: on closing a group naming more than one
/// `<staff>` among those, the first one's staff becomes home and every other
/// non-`<chord/>` member is recorded against it. A `<chord/>` note takes its
/// base's — the previous non-`<chord/>` note of that voice — mapping only if
/// the base itself crossed; a chord head that merely happens to name a
/// different staff from an uncrossed base is left out, so `read_note`'s own
/// crossed-head placement rule still handles it. A grace note is never mapped
/// here: `grace_places` decides where it waits.
fn crossed_notes(element: &Element) -> BTreeMap<usize, (usize, i8)> {
    // A group's non-`<chord/>` members as (ordinal, staff), and its chord
    // heads as (ordinal, base ordinal) — resolved against the base's own
    // mapping only after the group's home staff is known.
    type Group = (Vec<(usize, usize)>, Vec<(usize, usize)>);

    let mut current: BTreeMap<u8, usize> = BTreeMap::new();
    let mut last_base: BTreeMap<u8, usize> = BTreeMap::new();
    // The group an `end` just closed, kept until the next non-`<chord/>` note
    // so the closing chord's own heads still reach it.
    let mut closed: BTreeMap<u8, usize> = BTreeMap::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut ordinal = 0usize;
    for child in &element.children {
        if child.name != "note" {
            continue;
        }
        let this_ordinal = ordinal;
        ordinal += 1;
        if child.child("grace").is_some() {
            continue;
        }
        let voice = voice_number(child.child_text("voice"));
        let staff = staff_index(child.child_text("staff"));
        if child.child("chord").is_some() {
            if let (Some(&index), Some(&base)) = (
                current.get(&voice).or(closed.get(&voice)),
                last_base.get(&voice),
            ) {
                groups[index].1.push((this_ordinal, base));
            }
            continue;
        }
        last_base.insert(voice, this_ordinal);
        closed.remove(&voice);
        match read_beams(child).first() {
            Some(BeamAction::Begin) => {
                groups.push((vec![(this_ordinal, staff)], Vec::new()));
                current.insert(voice, groups.len() - 1);
            }
            Some(BeamAction::End) => {
                let index = *current.entry(voice).or_insert_with(|| {
                    groups.push((Vec::new(), Vec::new()));
                    groups.len() - 1
                });
                groups[index].0.push((this_ordinal, staff));
                current.remove(&voice);
                closed.insert(voice, index);
            }
            Some(_) => {
                let index = *current.entry(voice).or_insert_with(|| {
                    groups.push((Vec::new(), Vec::new()));
                    groups.len() - 1
                });
                groups[index].0.push((this_ordinal, staff));
            }
            None => {}
        }
    }
    let mut crossed = BTreeMap::new();
    for (members, chord_heads) in groups {
        let Some(&(_, home)) = members.first() else {
            continue;
        };
        let mut shifted: BTreeMap<usize, i8> = BTreeMap::new();
        for &(ordinal, staff) in &members {
            if staff != home {
                let shift = staff as i8 - home as i8;
                crossed.insert(ordinal, (home, shift));
                shifted.insert(ordinal, shift);
            }
        }
        for &(ordinal, base) in &chord_heads {
            if let Some(&shift) = shifted.get(&base) {
                crossed.insert(ordinal, (home, shift));
            }
        }
    }
    crossed
}

/// Where each grace of the bar waits, by its `<note>` ordinal (graces
/// counted, as `crossed_notes` counts them): the staff its principal is read
/// into, and how many staves below the staff that principal is drawn on the
/// grace is written. The principal is the next non-grace note of the grace's
/// voice, on any staff, with no `<backup>` between them; the staff it is read
/// into is `staff_of` that note (its home staff if its voice crosses),
/// and the shift is the grace's `<staff>` minus the principal's `<staff>`. A
/// grace with no such principal is absent and waits on its own staff.
///
/// A `<backup>` ends the link because several voices, numbered alike on
/// different staves, are written one after another: a grace closing one
/// staff's voice would otherwise land in front of the next staff's first
/// note.
fn grace_places(
    element: &Element,
    crossed: &BTreeMap<usize, (usize, i8)>,
) -> BTreeMap<usize, (usize, i8)> {
    let mut places = BTreeMap::new();
    // Graces waiting on the next non-grace note of their voice, as
    // (ordinal, own staff).
    let mut pending: BTreeMap<u8, Vec<(usize, usize)>> = BTreeMap::new();
    let mut ordinal = 0usize;
    for child in &element.children {
        match child.name.as_str() {
            "backup" => pending.clear(),
            "note" => {
                let this_ordinal = ordinal;
                ordinal += 1;
                let voice = voice_number(child.child_text("voice"));
                let staff = staff_index(child.child_text("staff"));
                if child.child("grace").is_some() {
                    pending
                        .entry(voice)
                        .or_default()
                        .push((this_ordinal, staff));
                } else if let Some(waiting) = pending.remove(&voice) {
                    let (read_into, _) = staff_of(crossed, this_ordinal, child);
                    for (grace, grace_staff) in waiting {
                        places.insert(grace, (read_into, grace_staff as i8 - staff as i8));
                    }
                }
            }
            _ => {}
        }
    }
    places
}

/// The staff `read_note`, `own_spans` and the `consumed` count key the note
/// at `ordinal` on, and the shift it is drawn with: its voice's home staff
/// where `crossed` has one for it, else the note's own `<staff>` with no
/// shift.
///
/// A pending clef or direction on a crossed note is taken from this staff,
/// not the one it is drawn on: it stands in front of the event in this
/// staff's voice, and the notehead moves without it.
fn staff_of(
    crossed: &BTreeMap<usize, (usize, i8)>,
    ordinal: usize,
    element: &Element,
) -> (usize, i8) {
    match crossed.get(&ordinal) {
        Some(&(home, shift)) => (home, shift),
        None => (staff_index(element.child_text("staff")), 0),
    }
}

/// Parses a MusicXML decimal tick count (`<divisions>`, `<duration>`,
/// `<offset>`): `[+-]digits[.digits]`, with at least one digit somewhere.
/// These elements are typed as XML `decimal`, so a source may give a
/// fractional tick count even though none of the four exporters this reader
/// targets do; `Beats` already represents anything the fraction can mean, so
/// this builds a `Ratio` directly instead of rounding to an integer first.
fn parse_decimal(text: &str) -> Option<Beats> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    if (whole.is_empty() && frac.is_empty())
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !frac.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    // A source-writable decimal has at most a handful of fractional digits;
    // bounding how many are kept stops `10i64.pow(scale)` from overflowing on
    // a pathological input instead of just failing to parse it.
    const MAX_SCALE: usize = 9;
    let scale = frac.len().min(MAX_SCALE);
    let whole = if whole.is_empty() { "0" } else { whole };
    let mantissa: i64 = format!("{whole}{}", &frac[..scale]).parse().ok()?;
    let mantissa = if negative { -mantissa } else { mantissa };
    Some(Beats::new(mantissa, 10i64.pow(scale as u32)))
}

fn invalid_value(element: &str, value: &str) -> MusicXmlError {
    MusicXmlError::InvalidValue {
        element: element.to_owned(),
        value: value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_note_is_one_division() {
        let one = Beats::from_integer(1);
        assert_eq!(ticks_to_whole_notes(one, one), Some(Beats::new(1, 4)));
        assert_eq!(
            ticks_to_whole_notes(Beats::from_integer(4), one),
            Some(Beats::new(1, 1))
        );
    }

    #[test]
    fn finer_divisions_describe_the_same_lengths() {
        let divisions = Beats::from_integer(480);
        assert_eq!(
            ticks_to_whole_notes(divisions, divisions),
            Some(Beats::new(1, 4))
        );
        assert_eq!(
            ticks_to_whole_notes(Beats::from_integer(720), divisions),
            Some(Beats::new(3, 8))
        );
        assert_eq!(
            ticks_to_whole_notes(Beats::from_integer(160), divisions),
            Some(Beats::new(1, 12))
        );
    }

    #[test]
    fn non_positive_divisions_have_no_conversion() {
        let four = Beats::from_integer(4);
        assert_eq!(ticks_to_whole_notes(four, Beats::from_integer(0)), None);
        assert_eq!(ticks_to_whole_notes(four, Beats::from_integer(-2)), None);
    }

    #[test]
    fn decimal_divisions_and_durations_convert_like_their_whole_equivalents() {
        assert_eq!(parse_decimal("1.5"), Some(Beats::new(3, 2)));
        assert_eq!(parse_decimal("0.75"), Some(Beats::new(3, 4)));
        assert_eq!(parse_decimal("-2.5"), Some(Beats::new(-5, 2)));
        assert_eq!(parse_decimal(""), None);
        assert_eq!(parse_decimal("1.2.3"), None);
        assert_eq!(
            ticks_to_whole_notes(Beats::new(3, 2), Beats::new(3, 2)),
            Some(Beats::new(1, 4))
        );
    }

    #[test]
    fn undotting_recovers_the_written_value() {
        assert_eq!(undotted(Beats::new(3, 4), 1, None), Beats::new(1, 2));
        let triplet = TupletRatio::new(3, 2);
        assert_eq!(
            undotted(Beats::new(1, 12), 0, Some(triplet)),
            Beats::new(1, 8)
        );
    }

    #[test]
    fn every_chord_kind_has_a_musicxml_name() {
        for (kind, _) in CHORD_KINDS {
            assert_eq!(
                chord_kind_from_musicxml(chord_kind_musicxml_name(kind)),
                Some(kind)
            );
        }
        assert_eq!(chord_kind_from_musicxml("seventh-flat-five"), None);
    }
}
