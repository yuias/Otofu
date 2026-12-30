use super::blocks::Block;
use super::directions::{hang, take_word, word_direction, words_of};
use super::lost::unwritten;
use super::marks::{
    apply_marks, ask_signs, asks_sign, clef_tokens, other_sign, set_sign, set_tuplet, take_slot,
};
use super::score::{clef_before, events_of, from_lowest, onsets, pitches, rhythm, source_voice};
use super::tokens::{Flat, Grace, Sort, flatten, stood_in};
use super::{Editing, StaffAt};
use crate::build::{self, CLEF_ON_FIRST, Laid, LaidVoice, Staffing};
use crate::check::{close, open_groups};
use crate::drums;
use crate::finding::Finding;
use crate::form::{self, Body, Length, Token};
use otofu_model::score::is_for_the_score;
use otofu_model::{
    Beats, Clef, ClefShape, Direction, DirectionKind, Duration, Event, Lyric, Score, StemDirection,
    TimeSignature, Voice,
};
use std::collections::HashSet;

/// A voice of a bar that a line changes.
pub(super) struct Change {
    pub(super) bar: usize,
    pub(super) staff: StaffAt,
    /// As the text numbers it.
    pub(super) voice: u8,
    /// As the score numbers it.
    pub(super) number: u8,
    pub(super) line: usize,
    pub(super) old: Vec<Flat>,
    pub(super) new: Vec<Flat>,
    pub(super) old_trailing: Vec<Clef>,
    pub(super) new_trailing: Vec<Clef>,
    pub(super) laid: LaidVoice,
    /// Whether the line takes the voice out.
    pub(super) removed: bool,
    /// Whether the onsets or lengths differ.
    pub(super) rhythm: bool,
}

/// The syllables held by events that are gone, and where they were.
pub(super) struct Orphaned {
    pub(super) bar: usize,
    pub(super) staff: StaffAt,
    pub(super) number: u8,
    pub(super) onset: Beats,
    pub(super) lyrics: Vec<Lyric>,
}

impl Editing {
    /// Lays out the voice lines of a block that change something.
    pub(super) fn changes(&mut self, block: &Block, sung: &HashSet<StaffAt>) -> Vec<Change> {
        let mut changes = Vec::new();
        for &(at, tokens, line) in &block.voices {
            let staff = (at.part, at.staff);
            if !self.reaches(staff, block.bar) {
                let finding = Finding::error("bar-unknown", "this staff has no such bar");
                self.fail(finding, block.bar, staff, at.voice, line);
                continue;
            }
            let time = self.time(staff, block.bar);
            let number = source_voice(&self.before, staff, at.voice);
            let shown = self.written.bars[block.bar].voices.get(&(staff, at.voice));
            let (old, old_trailing) = flatten(shown.map_or(&[], Vec::as_slice));
            let measure = &self.before.parts[at.part].staves[at.staff].measures[block.bar];
            let held = events_of(measure, number);

            let removed = tokens.is_empty();
            let mut tokens = tokens.to_vec();
            if removed {
                let others = measure
                    .voices
                    .iter()
                    .any(|voice| voice.number != number && !voice.events.is_empty());
                // A staff keeps its first voice, which rests where it is
                // taken out.
                if !held.is_empty() && (at.voice == 1 || !others) {
                    tokens = self.rests(block, staff);
                }
            }
            let (new, new_trailing) = flatten(&tokens);
            // `show` writes such a group as a whole one, so the line sent back
            // means it to be one.
            if !open_groups(held).is_empty() {
                self.unclosed.push((block.bar, staff, number));
            }
            if (&new, &new_trailing) == (&old, &old_trailing) {
                continue;
            }

            let on = Staffing {
                staff: at.staff,
                staves: self.before.parts[at.part].staves.len(),
                sung: sung.contains(&staff),
            };
            let mut found = Vec::new();
            let laid = build::lay(&stood_in(&tokens), &time, on, &mut found);
            let lengths: Vec<_> = laid
                .events
                .iter()
                .map(|laid| {
                    let event = &laid.event;
                    (event.whole_notes(&time), event.duration().tuplet())
                })
                .collect();
            let differs = lengths != rhythm(held, &time);
            // A bar that holds a tuplet the form would not write keeps it as
            // long as the rhythm stands.
            found.retain(|finding| differs || finding.code != "tuplet-count");
            let failed = !found.is_empty();
            for finding in found {
                self.fail(finding, block.bar, staff, at.voice, line);
            }
            if failed {
                continue;
            }
            changes.push(Change {
                bar: block.bar,
                staff,
                voice: at.voice,
                number,
                line,
                old,
                new,
                old_trailing,
                new_trailing,
                laid,
                removed,
                rhythm: differs,
            });
        }
        changes
    }

    /// Stops the tuplets that the lines sent left without a stop.
    pub(super) fn close_tuplets(&mut self) {
        for &(bar, (part, staff), number) in &self.unclosed {
            let measure = &mut self.next.parts[part].staves[staff].measures[bar];
            if let Some(voice) = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == number)
            {
                for (range, _) in open_groups(&voice.events) {
                    close(&mut voice.events[range.end - 1]);
                }
            }
        }
    }

    /// The rests of a whole bar, or of a short one.
    fn rests(&self, block: &Block, staff: StaffAt) -> Vec<Token> {
        let rest = |length| {
            Token::Event(form::Event {
                graces: Vec::new(),
                body: Body::Rest,
                length: Some(length),
                marks: Vec::new(),
            })
        };
        let time = self.time(staff, block.bar);
        let longest = self.longest(block.bar, &time);
        match longest {
            Some(length) if time.is_printed() && length < time.measure_length() => {
                let from = match block.bar {
                    0 => time.measure_length() - length,
                    _ => Beats::default(),
                };
                time.rests(from, length)
                    .into_iter()
                    .map(|duration| {
                        rest(match duration {
                            Duration::Written { value, dots, .. } => Length::Value { value, dots },
                            Duration::Measure => Length::Bar,
                            Duration::Exact(length) => Length::Exact(length),
                        })
                    })
                    .collect()
            }
            _ => vec![rest(Length::Bar)],
        }
    }

    /// The longest voice of the bar at `bar` over all staves, those that rest
    /// the whole bar aside.
    fn longest(&self, bar: usize, time: &TimeSignature) -> Option<Beats> {
        self.before
            .parts
            .iter()
            .flat_map(|part| &part.staves)
            .filter_map(|staff| staff.measures.get(bar))
            .flat_map(|measure| &measure.voices)
            .filter(|voice| {
                !voice
                    .events
                    .iter()
                    .all(|event| event.duration() == Duration::Measure)
            })
            .map(|voice| voice.length(time))
            .max()
    }

    /// Puts the voices of one staff of one bar as its lines have them.
    pub(super) fn merge(&mut self, staff: StaffAt, bar: usize, changes: &[&Change], sung: bool) {
        let (part, held) = staff;
        let time = self.time(staff, bar);
        let mut measure = self.next.parts[part].staves[held].measures[bar].clone();
        let zero = Beats::default();

        // Words and dynamics first, while every event is where `show` saw it.
        // Those to hang once the new events are in place, by voice and moment.
        let mut pending: Vec<(u8, Beats, Direction)> = Vec::new();
        for change in changes {
            let old_at = onsets(events_of(&measure, change.number), &time);
            let new_at = laid_onsets(change, &time);
            let old = words_of(&change.old, &old_at);
            let mut new = words_of(&change.new, &new_at);
            for (onset, mark) in old {
                let kept = new.iter().position(|held| *held == (onset, mark.clone()));
                match kept {
                    Some(at) => {
                        new.remove(at);
                        // It stays on its note, which may not be where it was
                        // drawn from before. One another voice holds stays put.
                        if change.rhythm
                            && let Some(direction) =
                                take_word(&mut measure, &time, change.number, onset, &mark, true)
                        {
                            let direction = Direction {
                                offset: zero,
                                ..direction
                            };
                            pending.push((change.number, onset, direction));
                        }
                    }
                    None => {
                        take_word(&mut measure, &time, change.number, onset, &mark, false);
                    }
                }
            }
            for (onset, mark) in new {
                if let Some(direction) = word_direction(&mark, sung) {
                    pending.push((change.number, onset, direction));
                }
            }
        }

        // Directions of events that are gone, by voice and moment.
        let mut orphans: Vec<(u8, Beats, Direction, bool)> = Vec::new();
        let mut clefs: Vec<(u8, Beats, Clef)> = Vec::new();
        for change in changes {
            let old: Vec<Event> = events_of(&measure, change.number).to_vec();
            let old_at = onsets(&old, &time);
            let new_at = laid_onsets(change, &time);
            let shown_clefs = clef_tokens(&change.old, &old_at);
            let new_clefs = clef_tokens(&change.new, &new_at);
            let mut used = vec![false; old.len()];
            let mut events = Vec::new();
            let mut moved_pitch = false;
            for (index, (new, laid)) in change.new.iter().zip(&change.laid.events).enumerate() {
                let length = laid.event.whole_notes(&time);
                let found = (0..old.len()).find(|&at| {
                    let (Some(flat), event) = (change.old.get(at), &old[at]) else {
                        return false;
                    };
                    !used[at]
                        && old_at[at] == new_at[index]
                        && event.whole_notes(&time) == length
                        && event.duration().tuplet() == laid.event.duration().tuplet()
                        && flat.length == new.length
                        && match (new.sort, event) {
                            (Sort::Unwritable, _) => flat.sort == Sort::Unwritable,
                            (Sort::Notes, Event::Chord(chord)) => {
                                flat.sort == Sort::Notes
                                    && pitches(&chord.notes)
                                        == new
                                            .heads
                                            .iter()
                                            .map(|head| (head.pitch, head.drum))
                                            .collect::<Vec<_>>()
                            }
                            (Sort::Rest | Sort::Space, Event::Rest(_)) => true,
                            _ => false,
                        }
                });
                let event = match found {
                    Some(at) => {
                        used[at] = true;
                        let mut event = old[at].clone();
                        let flat = &change.old[at];
                        apply_marks(&mut event, flat, new, &laid.event, &mut self.named);
                        if flat.graces != new.graces {
                            self.graces(&mut event, flat, new, &laid.event);
                        }
                        if flat.tuplet != new.tuplet {
                            set_tuplet(&mut event, &laid.event);
                        }
                        event
                    }
                    None => {
                        if new.sort == Sort::Unwritable {
                            let finding = Finding::error(
                                "unwritable",
                                "x stands for what show cannot write, and only where that \
                                 still stands; write notes or rests",
                            );
                            self.fail(finding, bar, staff, change.voice, change.line);
                        }
                        let mut event = self.new_event(&laid.event);
                        ask_signs(&mut event, new, &mut self.named);
                        // The same slot keeps how it was beamed and bracketed.
                        if !change.rhythm
                            && let Some(was) = old.get(index)
                        {
                            take_slot(&mut event, was);
                        }
                        event
                    }
                };
                moved_pitch |= match &event {
                    Event::Chord(chord) => !old.iter().zip(&old_at).any(|(was, &onset)| {
                        onset == new_at[index]
                            && matches!(was, Event::Chord(was)
                                    if pitches(&was.notes) == pitches(&chord.notes))
                    }),
                    Event::Rest(_) => false,
                };
                events.push(event);
            }

            for (at, was) in old.iter().enumerate() {
                if used[at] {
                    continue;
                }
                let mut directions = was.directions();
                // With the rhythm as it was, the new event in the same slot
                // takes them over just as they stood.
                if !change.rhythm
                    && let Some(event) = events.get_mut(at)
                {
                    event.directions_mut().extend_from_slice(directions);
                    directions = &[];
                }
                for (index, direction) in directions.iter().enumerate() {
                    let for_score = is_for_the_score(directions, index);
                    orphans.push((
                        change.number,
                        old_at[at] + direction.offset,
                        direction.clone(),
                        for_score,
                    ));
                }
                if let Some(clef) = was.clef_change()
                    && !shown_clefs.contains(&(old_at[at], clef))
                {
                    clefs.push((change.number, old_at[at], clef));
                }
                if let Event::Chord(chord) = was
                    && !chord.lyrics.is_empty()
                {
                    self.orphaned.push(Orphaned {
                        bar,
                        staff,
                        number: change.number,
                        onset: old_at[at],
                        lyrics: chord.lyrics.clone(),
                    });
                }
                // Where nothing stands in its slot, what only it had is gone.
                for what in unwritten(was) {
                    self.lose(bar, Some(staff), Some(change.voice), what);
                }
            }

            // A clef the line wrote and writes no longer, or writes anew.
            for (event, &onset) in events.iter_mut().zip(&new_at) {
                for &(at, clef) in &shown_clefs {
                    if at == onset
                        && !new_clefs.contains(&(at, clef))
                        && event.clef_change() == Some(clef)
                    {
                        *event.clef_change_mut() = None;
                    }
                }
                for &(at, clef) in &new_clefs {
                    // Written anew, or written still over a note that is new.
                    let held = old
                        .iter()
                        .zip(&old_at)
                        .any(|(was, &held)| held == at && was.clef_change() == Some(clef));
                    if at == onset && (held || !shown_clefs.contains(&(at, clef))) {
                        *event.clef_change_mut() = Some(clef);
                    }
                }
            }

            // A note and a rest that changed places may stand under a beam.
            if !change.rhythm
                && old.iter().zip(&events).any(|(was, event)| {
                    matches!(was, Event::Rest(_)) != matches!(event, Event::Rest(_))
                })
            {
                otofu_session::keep_beams(&old, &mut events);
            }

            // Beams and stems follow the notes.
            if change.rhythm || moved_pitch {
                for event in &mut events {
                    if let Event::Chord(chord) = event {
                        if change.rhythm {
                            chord.beams.clear();
                        }
                        chord.stem = StemDirection::Automatic;
                    }
                }
            }

            let slot = measure
                .voices
                .iter()
                .position(|voice| voice.number == change.number);
            match slot {
                Some(slot) if events.is_empty() => {
                    measure.voices.remove(slot);
                }
                Some(slot) => measure.voices[slot].events = events,
                None if events.is_empty() => {}
                None => {
                    let at = measure
                        .voices
                        .iter()
                        .position(|voice| voice.number > change.number)
                        .unwrap_or(measure.voices.len());
                    measure.voices.insert(
                        at,
                        Voice {
                            number: change.number,
                            events,
                        },
                    );
                }
            }
        }

        let mut ahead = 0;
        for (number, moment, direction, for_score) in orphans {
            // Bar items and chord names belong to the staff, not to a voice.
            let own = !for_score && !matches!(direction.kind, DirectionKind::Harmony(_));
            let at = if for_score { ahead } else { usize::MAX };
            hang(
                &mut measure,
                &time,
                own.then_some(number),
                moment,
                direction,
                at,
            );
            ahead += usize::from(for_score);
        }
        for (number, moment, direction) in pending {
            hang(
                &mut measure,
                &time,
                Some(number),
                moment,
                direction,
                usize::MAX,
            );
        }
        for (number, moment, clef) in clefs {
            let Some(voice) = measure
                .voices
                .iter_mut()
                .find(|voice| voice.number == number)
            else {
                continue;
            };
            let at = onsets(&voice.events, &time)
                .iter()
                .position(|&onset| onset >= moment);
            if let Some(at) = at {
                *voice.events[at].clef_change_mut() = Some(clef);
            }
        }
        self.next.parts[part].staves[held].measures[bar] = measure;
        self.clef(staff, bar, changes);
    }

    /// The clef a line opens with is the bar's. One left out stays.
    fn clef(&mut self, staff: StaffAt, bar: usize, changes: &[&Change]) {
        for change in changes {
            if change.new_trailing != change.old_trailing
                && !change.new_trailing.is_empty()
                && !change.new.is_empty()
            {
                let finding = Finding::error(
                    "bad-mark",
                    "no note follows clef=; put it on the line of the next bar",
                );
                self.fail(finding, bar, staff, change.voice, change.line);
            }
        }
        let leading = |flats: &[Flat], trailing: &[Clef]| {
            flats
                .first()
                .map_or(trailing, |flat| &flat.clefs)
                .last()
                .copied()
        };
        self.further_clefs(staff, bar, changes);
        let Some(clef) = changes.iter().find_map(|change| {
            let new = leading(&change.new, &change.new_trailing);
            new.filter(|_| new != leading(&change.old, &change.old_trailing))
        }) else {
            return;
        };
        let previous = clef_before(&self.next, staff, bar);
        let time = self.time(staff, bar);
        let measure = &mut self.next.parts[staff.0].staves[staff.1].measures[bar];
        measure.attributes.clef = (bar == 0 || clef != previous).then_some(clef);
        for voice in &mut measure.voices {
            let at = onsets(&voice.events, &time);
            for (event, onset) in voice.events.iter_mut().zip(at) {
                if onset == Beats::default() {
                    *event.clef_change_mut() = None;
                }
                // The height of a rest was given as a pitch in the old clef.
                if let Event::Rest(rest) = event {
                    rest.position = None;
                }
            }
        }
    }

    /// Refuses a clef that a line of a further voice writes and did not have,
    /// unless the first voice of the bar says it there too.
    fn further_clefs(&mut self, staff: StaffAt, bar: usize, changes: &[&Change]) {
        let time = self.time(staff, bar);
        // The clefs of a line: the one it opens with and those within it.
        let said = |flats: &[Flat], trailing: &[Clef], at: &[Beats]| -> Vec<(Beats, Clef)> {
            let leading = flats.first().map_or(trailing, |flat| &flat.clefs).last();
            let mut said: Vec<(Beats, Clef)> = leading
                .map(|&clef| (Beats::default(), clef))
                .into_iter()
                .collect();
            said.extend(clef_tokens(flats, at));
            said
        };
        let changed = |voice: u8| changes.iter().find(|change| change.voice == voice);
        // The voices the bar has once the lines are in, the first of them first.
        let shown = &self.written.bars[bar].voices;
        let first = shown
            .keys()
            .filter(|(at, _)| *at == staff)
            .map(|&(_, voice)| voice)
            .filter(|&voice| changed(voice).is_none())
            .chain(
                changes
                    .iter()
                    .filter(|change| !change.new.is_empty())
                    .map(|change| change.voice),
            )
            .min();
        let Some(first) = first else {
            return;
        };
        let held = match changed(first) {
            Some(change) => said(
                &change.new,
                &change.new_trailing,
                &laid_onsets(change, &time),
            ),
            None => {
                let (flats, trailing) =
                    flatten(shown.get(&(staff, first)).map_or(&[], Vec::as_slice));
                let number = source_voice(&self.before, staff, first);
                let measure = &self.before.parts[staff.0].staves[staff.1].measures[bar];
                let at = onsets(events_of(measure, number), &time);
                said(&flats, &trailing, &at)
            }
        };
        for change in changes.iter().filter(|change| change.voice != first) {
            let number = change.number;
            let measure = &self.before.parts[staff.0].staves[staff.1].measures[bar];
            let was = said(
                &change.old,
                &change.old_trailing,
                &onsets(events_of(measure, number), &time),
            );
            let misplaced = said(
                &change.new,
                &change.new_trailing,
                &laid_onsets(change, &time),
            )
            .into_iter()
            .any(|clef| !was.contains(&clef) && !held.contains(&clef));
            if misplaced {
                let finding = Finding::error("bad-mark", CLEF_ON_FIRST);
                self.fail(finding, bar, staff, change.voice, change.line);
            }
        }
    }

    /// An event as laid out, with ids of its own and without the marks that are
    /// hung by where they stand.
    fn new_event(&mut self, laid: &Event) -> Event {
        let mut event = laid.clone();
        event.directions_mut().clear();
        *event.clef_change_mut() = None;
        match &mut event {
            Event::Chord(chord) => {
                chord.id = self.mint();
                for note in &mut chord.notes {
                    note.id = self.mint();
                }
                for grace in &mut chord.graces {
                    grace.id = self.mint();
                    for note in &mut grace.notes {
                        note.id = self.mint();
                    }
                }
            }
            Event::Rest(rest) => rest.id = self.mint(),
        }
        event
    }

    /// The grace notes of a note that is kept, those that are the same staying
    /// as they are.
    fn graces(&mut self, event: &mut Event, old: &Flat, new: &Flat, laid: &Event) {
        let laid = self.new_event(laid);
        let (Event::Chord(chord), Event::Chord(laid)) = (event, laid) else {
            return;
        };
        let mut held: Vec<Option<otofu_model::Grace>> = chord.graces.drain(..).map(Some).collect();
        for (mut grace, flat) in laid.graces.into_iter().zip(&new.graces) {
            let same = |was: &Grace| {
                was.slash == flat.slash
                    && was.length == flat.length
                    && was.heads.len() == flat.heads.len()
                    && was
                        .heads
                        .iter()
                        .zip(&flat.heads)
                        .all(|(a, b)| (a.pitch, a.drum) == (b.pitch, b.drum))
            };
            let found = (0..held.len())
                .find(|&at| held[at].is_some() && old.graces.get(at).is_some_and(same));
            if let Some(at) = found
                && let Some(mut kept) = held[at].take()
            {
                let order = from_lowest(&kept.notes);
                for ((&note, was), is) in order.iter().zip(&old.graces[at].heads).zip(&flat.heads) {
                    if other_sign(was, is) {
                        set_sign(&mut kept.notes[note], is, &mut self.named);
                    }
                }
                kept.staff_shift = grace.staff_shift;
                grace = kept;
            } else {
                for (note, head) in grace.notes.iter_mut().zip(&flat.heads) {
                    if asks_sign(head) {
                        set_sign(note, head, &mut self.named);
                    }
                }
            }
            chord.graces.push(grace);
        }
    }
}

fn laid_onsets(change: &Change, time: &TimeSignature) -> Vec<Beats> {
    let mut onset = Beats::default();
    change
        .laid
        .events
        .iter()
        .map(|laid: &Laid| {
            let at = onset;
            onset += laid.event.whole_notes(time);
            at
        })
        .collect()
}

impl Editing {
    /// Refuses a drum's name under a pitched clef, and a pitch on a staff
    /// where names are written, among the lines that change something. The
    /// clefs are those of the bars as the lines leave them.
    pub(super) fn drums(&mut self, blocks: &[Block], changes: &[Change]) {
        for change in changes {
            let (part, staff) = change.staff;
            let at = (part, staff, change.voice);
            let tokens = blocks
                .iter()
                .filter(|block| block.bar == change.bar)
                .flat_map(|block| &block.voices)
                .find(|(held, ..)| (held.part, held.staff, held.voice) == at)
                .map_or(&[][..], |&(_, tokens, _)| tokens);
            let measure = &self.next.parts[part].staves[staff].measures[change.bar];
            let clef = measure
                .attributes
                .clef
                .unwrap_or_else(|| clef_before(&self.next, change.staff, change.bar));
            let mut percussion = clef.shape == ClefShape::Percussion;
            // A file may have pitches on a percussion staff, which stay
            // writable there.
            let pitches = pitched_under_percussion(&self.before, change.staff);
            if let Some(message) = drums::misplaced(tokens, &mut percussion, pitches) {
                let finding = Finding::error("drum-staff", message);
                self.fail(finding, change.bar, change.staff, change.voice, change.line);
            }
        }
    }
}

fn pitched_under_percussion(score: &Score, (part, staff): StaffAt) -> bool {
    let mut clef = Clef::TREBLE;
    score.parts[part].staves[staff]
        .measures
        .iter()
        .any(|measure| {
            clef = measure.attributes.clef.unwrap_or(clef);
            measure
                .voices
                .iter()
                .flat_map(|voice| &voice.events)
                .any(|event| {
                    clef = event.clef_change().unwrap_or(clef);
                    clef.shape == ClefShape::Percussion
                        && matches!(event, Event::Chord(chord) if chord
                            .notes
                            .iter()
                            .any(|note| note.pitch().is_some()))
                })
        })
}
