//! What is hidden, drawn in light grey on the screen so that it can be picked
//! and shown again. None of it is part of [`Session::drawing`], so none of it
//! is printed or exported.
//!
//! The marks are composed over the engraved page, as the preview of an entry
//! is: the hidden event is made visible in a copy of its bar and drawn alone.

use super::preview::{column_of, readings_of};
use super::*;
use otofu_drawlist::{DrawItem, Ink};
use otofu_engrave::layout::Mark;
use otofu_engrave::{Lone, to_items};

const GREY: Ink = Ink::Rgb {
    r: 176,
    g: 176,
    b: 176,
};

/// What a screen adds to one page.
pub(super) struct Faint {
    pub marks: Vec<Mark>,
    /// The printed page with `marks` on it.
    pub page: Page,
}

/// Whether an event is left off the printed page and yet has its room there.
/// What keeps none, a gap in a voice or a note a file gave no room, stays
/// unseen: it could lie on what is printed.
fn keeps_room(event: &Event) -> bool {
    unprinted(event)
        && match event {
            Event::Chord(chord) => chord.spaced_when_hidden,
            Event::Rest(rest) => rest.spaced_when_hidden,
        }
}

fn holds_hidden(measure: &Measure) -> bool {
    measure
        .voices
        .iter()
        .any(|voice| voice.events.iter().any(keeps_room))
}

impl Session {
    pub(super) fn faint_marks(&self, page: usize) -> &[Mark] {
        self.faint.get(&page).map_or(&[], |faint| &faint.marks)
    }

    /// The pages of the layout that have something hidden to show.
    pub(super) fn faint_pages(&self) -> BTreeMap<usize, Faint> {
        // Most scores hide nothing and are to pay nothing for this.
        let any = self
            .score
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .flat_map(|staff| &staff.measures)
            .any(holds_hidden);
        if !any {
            return BTreeMap::new();
        }
        // The first bar of each drawn one, which tells a gathered rest.
        let starts: Vec<usize> = self
            .layout
            .pages
            .iter()
            .flat_map(|page| &page.systems)
            .filter_map(|system| system.staves.first())
            .flat_map(|staff| &staff.measures)
            .map(|drawn| drawn.index)
            .collect();
        let metrics = Metrics::with_lines(&self.font, self.text.as_ref(), &self.engraved.lines)
            .with_grace_size(self.engraved.graces.size)
            .with_cue_size(self.engraved.cues.size);

        let mut pages = BTreeMap::new();
        for (number, page) in self.layout.pages.iter().enumerate() {
            let mut marks = Vec::new();
            for drawn_staff in page.systems.iter().flat_map(|system| &system.staves) {
                let (part, staff) = (drawn_staff.part, drawn_staff.staff);
                for drawn in &drawn_staff.measures {
                    let Some(measure) = self.score.parts[part].staves[staff]
                        .measures
                        .get(drawn.index)
                    else {
                        continue;
                    };
                    // A bar in slashes is engraved from a rewritten copy, so
                    // its notes have no place of their own on the page.
                    if measure.style.is_some() || !holds_hidden(measure) {
                        continue;
                    }
                    let next = starts.get(starts.partition_point(|&start| start <= drawn.index));
                    if next.copied().unwrap_or(self.score.measure_count()) > drawn.index + 1 {
                        continue;
                    }
                    let Some(force) = self.in_force(part, staff, drawn.index) else {
                        continue;
                    };
                    let displacement = Displacement::of(&self.score, part, staff);
                    let readings = readings_of(measure, drawn.index, &force, &displacement);
                    for (voice, held) in measure.voices.iter().enumerate() {
                        let mut onset = Beats::default();
                        for (event, written) in held.events.iter().enumerate() {
                            if keeps_room(written) {
                                let mut shown = measure.clone();
                                match &mut shown.voices[voice].events[event] {
                                    Event::Chord(chord) => {
                                        chord.notes.iter_mut().for_each(|note| note.visible = true);
                                    }
                                    Event::Rest(rest) => rest.visible = true,
                                }
                                let x = place::x_at(drawn, onset, drawn.length);
                                let lone = Lone {
                                    measure: &shown,
                                    time: &force.time,
                                    readings: &readings,
                                    voice,
                                    event,
                                    drawn,
                                    staff_top: drawn_staff.top,
                                    x: column_of(drawn, x, onset),
                                    // Drawn as one with another voice's rest,
                                    // it could not be picked.
                                    own_place: true,
                                };
                                marks.extend(lone.event_marks(&metrics));
                            }
                            onset += written.whole_notes(&force.time);
                        }
                    }
                }
            }
            if !marks.is_empty() {
                let page = self.painted_over(number, &marks);
                pages.insert(number, Faint { marks, page });
            }
        }
        pages
    }

    /// The printed page `number` with `marks` added in grey, each naming what
    /// it draws, by which a front end colours and lifts it.
    fn painted_over(&self, number: usize, marks: &[Mark]) -> Page {
        let mut page = self.drawing.pages[number].clone();
        for mark in marks {
            let source = mark.source.map(|source| otofu_drawlist::Source {
                id: source.id.number(),
                nth: source.nth,
            });
            for mut item in to_items(std::slice::from_ref(mark), &self.font) {
                match &mut item {
                    DrawItem::Glyph(glyph) => glyph.ink = GREY,
                    DrawItem::Line(line) => line.ink = GREY,
                    DrawItem::Path { ink, .. } => *ink = GREY,
                    DrawItem::Text(text) => text.ink = GREY,
                }
                page.push_from(source, item);
            }
        }
        page
    }
}
