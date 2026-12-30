//! Bars a staff prints in slashes; see [`BarStyle`].
//!
//! They are engraved from a copy of the score in which the bar's first voice is
//! rewritten as ordinary events, so nothing that lays the score out knows of
//! the styles.

use std::borrow::Cow;
use std::collections::HashSet;

use otofu_model::{
    BarStyle, BeamAction, Beats, Chord, Clef, ClefShape, Duration, Event, Id, Measure, Note,
    NotePlacement, NoteValue, NoteheadShape, Pitch, Rest, Score, SpannerKind, StemDirection, Step,
    TimeSignature, Voice,
};

use crate::plan::fills_whole_measure;

/// No pitch and no stated place, which is the middle line in every clef.
const MIDDLE_LINE: NotePlacement = NotePlacement::Unpitched {
    display: None,
    sound: None,
};

/// What the spanners of a part may no longer end on.
#[derive(Default)]
struct Unprinted {
    /// Events and notes that are not on the page.
    gone: HashSet<Id>,
    /// Notes that became slash heads, which a glissando has no pitch to run to.
    heads: HashSet<Id>,
}

/// `score` with every bar style written out as the events it prints. Borrowed
/// where no bar has one, so that such a score costs no copy.
pub(crate) fn styled(score: &Score) -> Cow<'_, Score> {
    let any = score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .flat_map(|staff| &staff.measures)
        .any(|measure| measure.style.is_some());
    if !any {
        return Cow::Borrowed(score);
    }
    let mut copy = score.clone();
    for part in &mut copy.parts {
        let mut unprinted = Unprinted::default();
        for staff in &mut part.staves {
            let mut time = TimeSignature::new(4, 4);
            let mut clef = Clef::TREBLE;
            for measure in &mut staff.measures {
                clef = measure.attributes.clef.unwrap_or(clef);
                if let Some(stated) = &measure.attributes.time {
                    time = stated.clone();
                }
                if measure.style.is_some() {
                    lower_rests(measure, &clef);
                }
                match measure.style.take() {
                    Some(BarStyle::Slashes) => slashes(measure, &time, &mut unprinted),
                    Some(BarStyle::Rhythm) => rhythm(measure, &mut unprinted),
                    None => {}
                }
            }
        }
        let Unprinted { gone, heads } = unprinted;
        part.spanners.retain(|spanner| {
            let ends = [spanner.from, spanner.to];
            let slides = matches!(spanner.kind, SpannerKind::Glissando { .. });
            !ends
                .iter()
                .any(|end| gone.contains(end) || slides && heads.contains(end))
        });
    }
    Cow::Owned(copy)
}

fn first_voice(measure: &Measure) -> Option<usize> {
    (0..measure.voices.len()).min_by_key(|&index| measure.voices[index].number)
}

/// Where the other voices' rests stand, in half spaces from the bottom line:
/// a rest reaches a space and a half up, and a slash a space down from the
/// middle line.
const REST_POSITION: i32 = -2;

/// Puts the rests of the voices after the first under the slashes, which would
/// otherwise be drawn over them.
fn lower_rests(measure: &mut Measure, clef: &Clef) {
    let first = first_voice(measure);
    // A percussion staff's rests are placed as on a treble staff.
    let clef = match clef.shape {
        ClefShape::Percussion => &Clef::TREBLE,
        _ => clef,
    };
    let place = clef.bottom_line_position() + REST_POSITION;
    let place = (Step::from_diatonic_index(place), place.div_euclid(7) as i8);
    for (index, voice) in measure.voices.iter_mut().enumerate() {
        if Some(index) == first {
            continue;
        }
        for event in &mut voice.events {
            if let Event::Rest(rest) = event {
                rest.position.get_or_insert(place);
            }
        }
    }
}

/// Replaces the first voice by a voice of slashes and, after it, its own events
/// unprinted, which the chord names and dynamics still hang on.
fn slashes(measure: &mut Measure, time: &TimeSignature, unprinted: &mut Unprinted) {
    // A lone whole-measure rest is as long as the bar turns out to be, so it
    // does not say that a pickup is as long as its metre.
    let length = measure
        .voices
        .iter()
        .filter(|voice| !fills_whole_measure(voice))
        .map(|voice| voice.length(time))
        .max()
        .filter(|length| *length > Beats::default())
        .unwrap_or_else(|| time.measure_length());

    // The slashes carry the bar's id: a click on one means the bar.
    let slash = |length| Event::Chord(slash_chord(measure.id, measure.id, written(length)));
    let mut events = Vec::new();
    let mut left = length;
    for beat in beats(time).into_iter().cycle() {
        if left < beat {
            break;
        }
        events.push(slash(beat));
        left -= beat;
    }
    if left > Beats::default() {
        events.push(if events.is_empty() {
            slash(left)
        } else {
            Event::Rest(Rest::spacer(Duration::Exact(left)))
        });
    }

    let index = first_voice(measure);
    let number = index.map_or(1, |index| measure.voices[index].number);
    let made = Voice { number, events };
    let Some(index) = index else {
        measure.voices.push(made);
        return;
    };
    for event in &mut measure.voices[index].events {
        unprinted.gone.extend(event.ids());
        *event = hidden(event, event.whole_notes(time));
    }
    measure.voices.insert(index, made);
}

/// `event` as nothing but its time and what is written over it.
fn hidden(event: &Event, length: Beats) -> Event {
    let duration = Duration::Exact(length);
    let id = event.id();
    let clef_change = event.clef_change();
    if event.directions().is_empty() {
        return Event::Rest(Rest {
            id,
            clef_change,
            ..Rest::spacer(duration)
        });
    }
    // A chord of an unprinted note keeps a column, where a name between two
    // beats then stands; a rest that is not printed gets none.
    let note = match event {
        Event::Chord(chord) => chord.notes.first().map_or(id, |note| note.id),
        Event::Rest(_) => id,
    };
    let mut chord = slash_chord(id, note, duration);
    chord.notes[0].visible = false;
    chord.directions = event.directions().to_vec();
    chord.clef_change = clef_change;
    Event::Chord(chord)
}

fn slash_chord(id: Id, note: Id, duration: Duration) -> Chord {
    Chord {
        id,
        notes: vec![Note {
            id: note,
            head: NoteheadShape::Slash,
            // Black whatever the beat: a half-note beat is still a slash.
            filled: Some(true),
            ..Note::placed(MIDDLE_LINE)
        }],
        stem: StemDirection::None,
        // Written beaming that joins nothing, or eighth beats would be beamed.
        beams: vec![BeamAction::ForwardHook],
        ..Chord::single(Pitch::new(Step::B, 0, 4), duration)
    }
}

/// The lengths a bar of `time` is beaten in, to be repeated while it lasts.
fn beats(time: &TimeSignature) -> Vec<Beats> {
    let groups = time.groups();
    // An additive metre in short values is beaten in its groups; one with a
    // group that is no beat is counted like any other metre.
    if groups.len() > 1
        && time.beat_type() >= 8
        && groups.iter().all(|group| matches!(group, 2 | 3))
    {
        let unit = i64::from(time.beat_type());
        return groups
            .iter()
            .map(|&group| Beats::new(i64::from(group), unit))
            .collect();
    }
    vec![time.beat_length()]
}

/// `length` as a plain or dotted value, where it is one.
fn written(length: Beats) -> Duration {
    match NoteValue::closest_at_most(length) {
        Some(value) if value.whole_notes() == length => Duration::new(value),
        Some(value) if value.whole_notes() * Beats::new(3, 2) == length => {
            Duration::dotted(value, 1)
        }
        _ => Duration::Exact(length),
    }
}

/// Prints each chord of the first voice as one slash head, with its rhythm and
/// marks as they are.
fn rhythm(measure: &mut Measure, unprinted: &mut Unprinted) {
    let Some(index) = first_voice(measure) else {
        return;
    };
    for event in &mut measure.voices[index].events {
        let Event::Chord(chord) = event else { continue };
        if chord.is_hidden() {
            continue;
        }
        chord.staff_shift = 0;
        one_head(&mut chord.notes, unprinted);
        for grace in &mut chord.graces {
            grace.staff_shift = 0;
            one_head(&mut grace.notes, unprinted);
        }
    }
}

/// Makes the notes one slash head, under the first one's id.
fn one_head(notes: &mut Vec<Note>, unprinted: &mut Unprinted) {
    let Some(first) = notes.first() else { return };
    let id = first.id;
    unprinted.gone.extend(notes[1..].iter().map(|note| note.id));
    unprinted.heads.insert(id);
    *notes = vec![Note {
        id,
        head: NoteheadShape::Slash,
        ..Note::placed(MIDDLE_LINE)
    }];
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Metrics;
    use crate::{EngraveOptions, Layout, MarkKind, MarkRole, MeasureLayout, bounds, engrave};
    use otofu_model::{Clef, Direction, DirectionKind, Harmony, Part, Staff};

    fn note(step: Step, value: NoteValue) -> Event {
        Event::Chord(Chord::single(Pitch::new(step, 0, 4), Duration::new(value)))
    }

    fn named(name: &str, value: NoteValue) -> Event {
        let mut event = note(Step::C, value);
        event.directions_mut().push(Direction {
            kind: DirectionKind::Harmony(Harmony::parse(name).expect("a chord name")),
            placement: None,
            source_height: None,
            offset: Beats::default(),
            shift: 0,
            align: None,
        });
        event
    }

    fn whole_rest() -> Event {
        Event::Rest(Rest::new(Duration::Measure))
    }

    /// One staff of bars in `time`, each given as its voices' events and all of
    /// them in `style`.
    fn score(time: TimeSignature, style: BarStyle, bars: Vec<Vec<Vec<Event>>>) -> Score {
        let measures = bars
            .into_iter()
            .enumerate()
            .map(|(index, voices)| {
                let mut measure = Measure::new(index as u32 + 1);
                if index == 0 {
                    measure.attributes.clef = Some(Clef::TREBLE);
                    measure.attributes.time = Some(time.clone());
                }
                measure.style = Some(style);
                measure.voices = (1..)
                    .zip(voices)
                    .map(|(number, events)| Voice { number, events })
                    .collect();
                measure
            })
            .collect();
        let mut score = Score {
            parts: vec![Part {
                source_id: "P1".into(),
                staves: vec![Staff::new(measures)],
                ..Part::default()
            }],
            ..Score::default()
        };
        score.assign_ids();
        score
    }

    fn font() -> Option<otofu_font::SmuflFont> {
        let Some(assets) = otofu_font::assets_dir() else {
            eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
            return None;
        };
        Some(otofu_font::SmuflFont::load_bravura(&assets).expect("the font should load"))
    }

    fn laid_out(score: &Score, font: &otofu_font::SmuflFont) -> Layout {
        engrave(
            score,
            font,
            &otofu_font::NominalText,
            &EngraveOptions::default(),
        )
    }

    /// Each notehead of a bar, left to right: whose it is, its glyph and place.
    fn heads(bar: &MeasureLayout) -> Vec<(Id, &'static str, f32, f32)> {
        let mut heads: Vec<_> = bar
            .marks
            .iter()
            .filter_map(|mark| match &mark.kind {
                MarkKind::Glyph(glyph) if glyph.role == MarkRole::Notehead => Some((
                    mark.source.expect("a head names what it draws").id,
                    glyph.glyph,
                    glyph.position.x,
                    glyph.position.y,
                )),
                _ => None,
            })
            .collect();
        heads.sort_by(|a, b| a.2.total_cmp(&b.2));
        heads
    }

    fn bar(layout: &Layout) -> &MeasureLayout {
        &layout.pages[0].systems[0].staves[0].measures[0]
    }

    #[test]
    fn slashes_follow_the_beats_of_the_metre() {
        let quarter = Duration::new(NoteValue::Quarter);
        let eighth = Duration::new(NoteValue::Eighth);
        let dotted = Duration::dotted(NoteValue::Quarter, 1);
        for (time, voice, expected) in [
            (TimeSignature::new(4, 4), whole_rest(), vec![quarter; 4]),
            (TimeSignature::new(6, 8), whole_rest(), vec![dotted; 2]),
            (TimeSignature::new(5, 8), whole_rest(), vec![eighth; 5]),
            (
                TimeSignature::grouped(vec![3, 2], 8),
                whole_rest(),
                vec![dotted, quarter],
            ),
            // A pickup of a quarter.
            (
                TimeSignature::new(4, 4),
                note(Step::G, NoteValue::Quarter),
                vec![quarter],
            ),
        ] {
            let score = score(time.clone(), BarStyle::Slashes, vec![vec![vec![voice]]]);
            let copy = styled(&score);
            let measure = &copy.parts[0].staves[0].measures[0];
            let durations: Vec<Duration> = measure.voices[0]
                .events
                .iter()
                .map(Event::duration)
                .collect();
            assert_eq!(durations, expected, "{time:?}");
            assert!(matches!(styled(&copy), Cow::Borrowed(_)));
        }
    }

    #[test]
    fn eighth_slashes_are_not_beamed() {
        let Some(font) = font() else { return };
        let score = score(
            TimeSignature::new(5, 8),
            BarStyle::Slashes,
            vec![vec![vec![whole_rest()]]],
        );
        let layout = laid_out(&score, &font);
        let heads = heads(bar(&layout));
        assert_eq!(heads.len(), 5);
        assert!(heads.windows(2).all(|pair| pair[0].2 < pair[1].2));
        assert!(bar(&layout).marks.iter().all(|mark| !matches!(
            mark.role(),
            MarkRole::Beam | MarkRole::Stem | MarkRole::Flag
        )));
    }

    #[test]
    fn a_chord_name_off_the_beat_stands_between_two_slashes() {
        let Some(font) = font() else { return };
        let score = score(
            TimeSignature::new(4, 4),
            BarStyle::Slashes,
            vec![vec![vec![
                note(Step::C, NoteValue::Quarter),
                note(Step::D, NoteValue::Eighth),
                named("G7", NoteValue::Eighth),
                note(Step::E, NoteValue::Half),
            ]]],
        );
        let id = score.parts[0].staves[0].measures[0].voices[0].events[2].id();
        let layout = laid_out(&score, &font);
        let slashes = heads(bar(&layout));
        let name = layout.pages[0].systems[0]
            .marks()
            .find(|mark| mark.role() == MarkRole::ChordSymbol)
            .expect("the name should be drawn");
        assert_eq!(name.source.map(|source| source.id), Some(id));
        let left = bounds(name, &Metrics::new(&font, &otofu_font::NominalText)).left;
        assert!(slashes[1].2 < left && left < slashes[2].2);
    }

    #[test]
    fn wide_names_on_neighbouring_beats_do_not_overlap() {
        let Some(font) = font() else { return };
        let score = score(
            TimeSignature::new(4, 4),
            BarStyle::Slashes,
            vec![vec![vec![
                named("F#m7b5/A#", NoteValue::Quarter),
                named("Bbmaj7/D", NoteValue::Quarter),
                note(Step::E, NoteValue::Half),
            ]]],
        );
        let ids: Vec<Id> = score.parts[0].staves[0].measures[0].voices[0]
            .events
            .iter()
            .map(Event::id)
            .collect();
        let layout = laid_out(&score, &font);
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let boxes = |id: Id| {
            layout.pages[0].systems[0]
                .marks()
                .filter(move |mark| {
                    mark.role() == MarkRole::ChordSymbol
                        && mark.source.is_some_and(|source| source.id == id)
                })
                .map(|mark| bounds(mark, &metrics))
        };
        let first = boxes(ids[0])
            .map(|rect| rect.right)
            .fold(f32::MIN, f32::max);
        let second = boxes(ids[1]).map(|rect| rect.left).fold(f32::MAX, f32::min);
        assert!(f32::MIN < first && first < second && second < f32::MAX);
    }

    #[test]
    fn a_second_voice_prints_beside_the_slashes() {
        let Some(font) = font() else { return };
        let score = score(
            TimeSignature::new(4, 4),
            BarStyle::Slashes,
            vec![vec![
                vec![note(Step::E, NoteValue::Whole)],
                vec![
                    note(Step::F, NoteValue::Half),
                    note(Step::F, NoteValue::Half),
                ],
            ]],
        );
        let measure = &score.parts[0].staves[0].measures[0];
        let layout = laid_out(&score, &font);
        let ids: Vec<Id> = heads(bar(&layout)).iter().map(|head| head.0).collect();
        let of = |id| ids.iter().filter(|head| **head == id).count();
        assert_eq!(of(measure.id), 4);
        for kick in &measure.voices[1].events {
            let Event::Chord(kick) = kick else {
                panic!("a chord")
            };
            assert_eq!(of(kick.notes[0].id), 1);
        }
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn bars_of_rest_in_slashes_are_not_gathered() {
        let Some(font) = font() else { return };
        let score = score(
            TimeSignature::new(4, 4),
            BarStyle::Slashes,
            vec![vec![vec![whole_rest()]]; 2],
        );
        let layout = laid_out(&score, &font);
        let bars = &layout.pages[0].systems[0].staves[0].measures;
        assert_eq!(bars.len(), 2);
        assert!(bars.iter().all(|bar| heads(bar).len() == 4));
    }

    #[test]
    fn a_rhythm_chord_prints_one_stemmed_head_on_the_middle_line() {
        let Some(font) = font() else { return };
        let mut chord = Chord::single(Pitch::new(Step::C, 0, 4), Duration::new(NoteValue::Quarter));
        chord.notes.push(Note::new(Pitch::new(Step::E, 0, 4)));
        chord.notes.push(Note::new(Pitch::new(Step::G, 0, 4)));
        let score = score(
            TimeSignature::new(1, 4),
            BarStyle::Rhythm,
            vec![vec![vec![Event::Chord(chord)]]],
        );
        let Event::Chord(chord) = &score.parts[0].staves[0].measures[0].voices[0].events[0] else {
            panic!("a chord")
        };
        let id = chord.notes[0].id;
        let layout = laid_out(&score, &font);
        let top = layout.pages[0].systems[0].staves[0].top;
        let heads = heads(bar(&layout));
        assert_eq!(heads.len(), 1);
        assert_eq!(
            (heads[0].0, heads[0].1, heads[0].3),
            (id, "noteheadSlashHorizontalEnds", top + 2.0)
        );
        let stems = bar(&layout)
            .marks
            .iter()
            .filter(|mark| mark.role() == MarkRole::Stem);
        assert_eq!(stems.count(), 1);
    }

    #[test]
    fn rests_of_the_second_voice_stand_under_the_slashes() {
        let Some(font) = font() else { return };
        let quarter_rest = || Event::Rest(Rest::new(Duration::new(NoteValue::Quarter)));
        let score = score(
            TimeSignature::new(4, 4),
            BarStyle::Slashes,
            vec![vec![
                vec![whole_rest()],
                (0..4).map(|_| quarter_rest()).collect(),
            ]],
        );
        let metrics = Metrics::new(&font, &otofu_font::NominalText);
        let layout = laid_out(&score, &font);
        let ink = |role: MarkRole| {
            let marks = bar(&layout).marks.iter();
            marks
                .filter(move |mark| mark.role() == role)
                .map(|mark| bounds(mark, &metrics))
        };
        let lowest = ink(MarkRole::Notehead)
            .map(|slash| slash.bottom)
            .fold(f32::MIN, f32::max);
        assert_eq!(ink(MarkRole::Rest).count(), 4);
        assert!(ink(MarkRole::Rest).all(|rest| rest.top > lowest));
    }
}
