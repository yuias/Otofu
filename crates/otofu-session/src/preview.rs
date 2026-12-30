//! What a click in entry mode would put on the page, drawn faint by a front
//! end before the click.
//!
//! The batch is the one the click would apply, carried out on a copy of the
//! score, and the event it brings is composed over the page as it stands. So
//! nothing here decides where a note goes or how it is written.

use super::*;
use otofu_drawlist::DrawItem;
use otofu_engrave::layout::{Mark, MeasureLayout};
use otofu_engrave::{Lone, to_items};
use otofu_model::{SpannerKind, StemDirection};

/// A preview and what it was composed from.
pub(super) struct Previewed {
    asked: (u64, View, QuarterForm, usize, bool, bool),
    entry: Entry,
    items: Vec<DrawItem>,
}

/// What a click in entry mode is set to put in.
#[derive(Debug, Clone, Copy)]
pub struct Aim {
    /// With the grace button on, `value` is the grace note's.
    pub with: With,
    pub rest: bool,
    pub gracing: bool,
    /// Shift: the note joins a chord, or a grace note.
    pub additive: bool,
}

impl KeyEntry {
    /// The ink of what a click at `point` on `page` would enter, in the page's
    /// staff spaces: empty where it would enter nothing, or where the page does
    /// not draw the place it would go, as for a bar the entry would append.
    ///
    /// The session is as it was on return.
    pub fn preview(
        &self,
        session: &mut Session,
        page: usize,
        point: Point,
        aim: Aim,
    ) -> Vec<DrawItem> {
        let With { value, voice, .. } = aim.with;
        let Some(spot) = session.spot(page, point) else {
            return Vec::new();
        };
        let bars = session.score.measure_count();
        // Read over the whole score, since a sign anywhere in it may decide.
        let form = session.quarter_form();
        session.near(spot.measure, |session| {
            // As the front ends take a click.
            let entry = if aim.gracing {
                session
                    .gracing(page, point, value, voice, aim.additive)
                    .ok()
            } else if aim.additive {
                session.chording(page, point, voice)
            } else {
                self.placing(session, page, point, aim.with, aim.rest)
            };
            entry
                .and_then(|entry| session.composed(page, &entry, bars, form, aim))
                .unwrap_or_default()
        })
    }
}

/// How many bars from the one clicked a preview reads, and how many before it.
/// A push ends at the first rests that can take it, so this is as far as an
/// entry usually reaches, and a tie or a waiting grace note comes from the bar
/// before.
const BARS_READ: usize = 3;
const BARS_BEFORE: usize = 2;

impl Session {
    /// Runs `then` with the score holding the music of only the bars near
    /// `measure`, and puts the rest back: the earlier bars keep what they
    /// state, such as clefs and keys, and the later ones are taken off.
    ///
    /// An entry in insert mode moves every later note on to the next rests,
    /// which in a full score is to its end, and much of the planning walks
    /// every note: far more work than a move of the pointer may take, and none
    /// of it changes where the entered note stands. What is lost is a refusal
    /// that only the later bars hold, such as a tuplet the push would leave
    /// across a barline: the preview then shows where the click says it cannot
    /// go.
    fn near<T>(&mut self, measure: usize, then: impl FnOnce(&mut Self) -> T) -> T {
        let bars = self.score.measure_count();
        let mut start = measure.saturating_sub(BARS_BEFORE);
        let mut end = (measure + BARS_READ).min(bars);
        let away: HashSet<Id> = loop {
            let ids = |from: usize, to: usize| -> HashSet<Id> {
                self.score
                    .parts
                    .iter()
                    .flat_map(|part| &part.staves)
                    .flat_map(|staff| {
                        let held = staff.measures.len();
                        &staff.measures[from.min(held)..to.min(held)]
                    })
                    .flat_map(|measure| &measure.voices)
                    .flat_map(|voice| &voice.events)
                    .flat_map(Event::ids)
                    .collect()
            };
            let before = ids(0, start);
            let after = ids(end, usize::MAX);
            // An octave line over the bars read is read whole, since the pitch
            // there hangs on it: also one with both ends outside them.
            let cut = self
                .score
                .parts
                .iter()
                .flat_map(|part| &part.spanners)
                .filter(|line| matches!(line.kind, SpannerKind::OctaveLine { .. }))
                .any(|line| {
                    let side = |id| (before.contains(&id), after.contains(&id));
                    side(line.from) != side(line.to)
                });
            // What a push appends follows the last bar, which refuses it where
            // it ends on a closing clef: not a refusal of the whole score's.
            let closed = end < bars
                && self.score.parts.iter().any(|part| {
                    part.staves.iter().any(|staff| {
                        staff
                            .measures
                            .get(end - 1)
                            .is_some_and(|measure| measure.closing_clef.is_some())
                    })
                });
            if !cut && !closed {
                break before.into_iter().chain(after).collect();
            }
            if cut {
                start = start.saturating_sub(BARS_READ);
                end = (end + BARS_READ).min(bars);
            } else {
                end += 1;
            }
        };

        let mut earlier = Vec::new();
        let mut later = Vec::new();
        let mut lines = Vec::new();
        for (p, part) in self.score.parts.iter_mut().enumerate() {
            for (s, staff) in part.staves.iter_mut().enumerate() {
                later.push(staff.measures.split_off(end.min(staff.measures.len())));
                for (index, held) in staff.measures.iter_mut().enumerate().take(start) {
                    // A clef changed inside a bar is in force after it, and is
                    // written on an event.
                    let changes = held
                        .voices
                        .iter()
                        .flat_map(|voice| &voice.events)
                        .any(|event| event.clef_change().is_some());
                    if !changes {
                        earlier.push((p, s, index, std::mem::take(&mut held.voices)));
                    }
                }
            }
            lines.push(part.spanners.clone());
            part.spanners
                .retain(|line| !away.contains(&line.from) && !away.contains(&line.to));
        }
        let answer = then(self);
        for (p, s, index, voices) in earlier {
            self.score.parts[p].staves[s].measures[index].voices = voices;
        }
        let mut later = later.into_iter();
        for (part, lines) in self.score.parts.iter_mut().zip(lines) {
            for staff in &mut part.staves {
                staff
                    .measures
                    .extend(later.next().expect("a tail for each staff"));
            }
            part.spanners = lines;
        }
        answer
    }

    /// The ink of what `entry` enters; `bars` is how many measures the pages
    /// know of.
    fn composed(
        &mut self,
        page: usize,
        entry: &Entry,
        bars: usize,
        form: QuarterForm,
        aim: Aim,
    ) -> Option<Vec<DrawItem>> {
        // A move of the pointer usually leaves the click doing what it did, and
        // the batch says what that is.
        let asked = (
            self.revision,
            self.view,
            form,
            page,
            aim.gracing,
            aim.additive,
        );
        if let Some(held) = &self.previewed
            && held.asked == asked
            && held.entry == *entry
        {
            return Some(held.items.clone());
        }
        let mut after = self.score.clone();
        carried_out(&mut after, entry.commands.clone(), 0, true, form).ok()?;
        // Read as the score the click would leave, over the pages as they are.
        let held = std::mem::replace(&mut self.score, after);
        let marks = self.entered_marks(page, entry, bars, aim);
        self.score = held;
        let items = to_items(&marks?, &self.font);
        self.previewed = Some(Previewed {
            asked,
            entry: entry.clone(),
            items: items.clone(),
        });
        Some(items)
    }

    /// The marks of what `entry` has entered, with the score holding it and the
    /// layout not.
    fn entered_marks(
        &self,
        page: usize,
        entry: &Entry,
        bars: usize,
        aim: Aim,
    ) -> Option<Vec<Mark>> {
        // The entry also names tied pieces and waiting grace notes; what the
        // click is for comes first of its kind.
        let found = entry.entered.iter().find_map(|&id| {
            let (at, grace) = match self.score.locate(id)? {
                Located::Note { event, .. } | Located::Rest(event) if !aim.gracing => (event, None),
                Located::GraceNote { event, grace, .. } if aim.gracing => (event, Some(grace)),
                _ => return None,
            };
            Some((id, at, grace))
        });
        let (id, at, grace) = found?;
        if at.measure >= bars {
            return None;
        }

        let staff = &self.score.parts[at.part].staves[at.staff];
        let measure = &staff.measures[at.measure];
        let force = self.in_force(at.part, at.staff, at.measure)?;
        let displacement = Displacement::of(&self.score, at.part, at.staff);
        let readings = readings_of(measure, at.measure, &force, &displacement);

        let onset = self.onset_of(at)?;
        let (on_page, system, x) = self.drawn_moment(at.measure, onset)?;
        if on_page != page {
            return None;
        }
        let drawn_staff = system
            .staves
            .iter()
            .find(|drawn| (drawn.part, drawn.staff) == (at.part, at.staff))?;
        let nth = drawn_staff
            .measures
            .iter()
            .rposition(|drawn| drawn.index <= at.measure)?;
        let drawn = &drawn_staff.measures[nth];

        let event = &measure.voices[at.voice].events[at.event];
        // A rest for the whole of a bar leaves a gathered rest as it is.
        if matches!(event, Event::Rest(rest) if rest.duration == Duration::Measure)
            && self
                .layout
                .pages
                .iter()
                .flat_map(|page| &page.systems)
                .filter_map(|system| system.staves.first())
                .flat_map(|held| &held.measures)
                .map(|held| held.index)
                .filter(|&index| index > drawn.index)
                .min()
                .unwrap_or(bars)
                > drawn.index + 1
        {
            return None;
        }

        let lone = Lone {
            measure,
            time: &force.time,
            readings: &readings,
            voice: at.voice,
            event: at.event,
            drawn,
            staff_top: drawn_staff.top,
            x: column_of(drawn, x, onset),
            own_place: false,
        };
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines)
            .with_grace_size(self.engraved.graces.size)
            .with_cue_size(self.engraved.cues.size);
        let chord = match event {
            Event::Chord(chord) => Some(chord),
            Event::Rest(_) => None,
        };

        if let (Some(chord), Some(index)) = (chord, grace) {
            // The left edge of the note led to, its accidental and arpeggio
            // included, as it stands now.
            let principal: HashSet<Id> = chord
                .notes
                .iter()
                .map(|note| note.id)
                .chain([chord.id])
                .collect();
            let right = drawn
                .marks
                .iter()
                .filter(|mark| {
                    matches!(
                        mark.role(),
                        MarkRole::Notehead | MarkRole::Accidental | MarkRole::Arpeggio
                    ) && mark
                        .source
                        .is_some_and(|source| principal.contains(&source.id))
                })
                .map(|mark| hit::bounds(mark, &metrics).left)
                .reduce(f32::min)?;
            let join = aim.additive.then_some(id);
            return Some(lone.grace_marks(&metrics, chord.graces[index].id, right, join));
        }
        if aim.additive {
            let chord = chord?;
            // A beam keeps its direction with a note added; a chord on its own
            // may turn its stem.
            let beamed = beam::groups(&measure.voices[at.voice], &force.time)
                .iter()
                .any(|group| group.events.contains(&at.event));
            let stem_up = drawn
                .marks
                .iter()
                .filter(|_| beamed && chord.stem == StemDirection::Automatic)
                .find_map(|mark| match &mark.kind {
                    MarkKind::Line(line)
                        if line.role == MarkRole::Stem
                            && mark.source == Some(Source::new(chord.id)) =>
                    {
                        Some(line.to.y < line.from.y)
                    }
                    _ => None,
                });
            return Some(lone.head_marks(&metrics, id, stem_up));
        }
        Some(lone.event_marks(&metrics))
    }
}

/// For each event of each voice of `measure`, the `index`th of its staff, the
/// clef it is read in and how many octaves an octave line displaces it, as
/// [`Lone`] takes them.
pub(super) fn readings_of(
    measure: &Measure,
    index: usize,
    force: &InForce,
    displacement: &Displacement,
) -> Vec<Vec<(Clef, i8)>> {
    let changes = measure.clef_changes(&force.time);
    measure
        .voices
        .iter()
        .map(|voice| {
            let mut onset = Beats::default();
            voice
                .events
                .iter()
                .map(|event| {
                    let clef = changes
                        .iter()
                        .rev()
                        .find(|(from, _)| *from <= onset)
                        .map_or(force.clef, |&(_, clef)| clef);
                    let reading = (clef, displacement.at((index, onset)));
                    onset += event.whole_notes(&force.time);
                    reading
                })
                .collect()
        })
        .collect()
}

/// `x`, where the moment is drawn, or where `drawn` has no column to tell it
/// by, a place that runs evenly with time across the empty bar, past the clef
/// and signatures.
pub(super) fn column_of(drawn: &MeasureLayout, x: f32, onset: Beats) -> f32 {
    if drawn
        .columns
        .iter()
        .any(|column| column.onset < drawn.length)
    {
        return x;
    }
    let across = if drawn.length > Beats::default() {
        (as_length(onset) / as_length(drawn.length)) as f32
    } else {
        0.0
    };
    drawn.content_start + across.clamp(0.0, 1.0) * (drawn.music_right - drawn.content_start)
}
