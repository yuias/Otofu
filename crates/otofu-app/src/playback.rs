//! Playing the score shown: what the player was started with, and where it
//! stopped.

use std::collections::{HashMap, HashSet};

use otofu_audio::{Level, Output, PlayError, Player, Start, State};
use otofu_model::{Beats, Id, Instrument, Score};
use otofu_playback::{
    Moment, PartSound, Performance, Tick, perform, played_order, seat_parts, seats, sound_of,
};
use otofu_session::{BarsTaken, Playhead, Session, View};

use crate::editor::Editor;

/// The player and what the app remembers about it.
pub struct Playback {
    player: Player,
    run: Option<Run>,
    stopped: Option<Stopped>,
    /// Percent of the written tempo. It outlasts a document and is not saved:
    /// it is how the user practises, not a property of the score.
    speed: u32,
    /// Parts that are muted or soloed, by id. Not saved. Ids repeat from one
    /// document to the next, so `close` forgets them.
    muted: HashSet<Id>,
    soloed: HashSet<Id>,
    /// The part of each seat, with the music revision it was found for. Finding
    /// the seats reads every note, and the levels are asked for on every frame.
    /// Revisions repeat from one document to the next, so `close` forgets it.
    seated: Option<(u64, Vec<usize>)>,
}

/// What the user selected that a Play starts from.
#[derive(Debug, Clone, PartialEq)]
pub enum Selected {
    /// The earliest of the selected notes, marks and rests, to the end.
    From(Moment),
    /// Selected bars, once and straight through, on the staves they take.
    Bars(BarsTaken),
}

/// What plays now. The performance is only valid for the music revision and view
/// it was made for; an edit, an undo or another view makes a new one under the
/// music, at the moment that was heard.
struct Run {
    performance: Performance,
    revision: u64,
    view: View,
    /// The speed the music was set up with.
    speed: u32,
    /// The last tick heard, for a device that is lost before it can be asked.
    heard: Tick,
    following: Following,
    /// The first staff's measure at each index of the score the performance
    /// was made from. Inserting, removing and undoing keep a measure's id, so
    /// the moment heard is found again where the measure is now.
    measures: Vec<Id>,
    scope: Scope,
    /// The parts the music was set up for, in order.
    players: Vec<PlayedPart>,
}

/// A part as the player knows it.
struct PlayedPart {
    id: Id,
    stated: Option<Instrument>,
    plays: Option<Instrument>,
    /// Its seats after the first: the program, `None` for the part's own, and
    /// whether it is raised. Their instruments are loaded under the seats'
    /// numbers, which the music refers to. The own program is left out since a
    /// rename may change it, and a renamed part goes on with what it has.
    changes: Vec<(Option<u8>, bool)>,
}

fn players(score: &Score) -> Vec<PlayedPart> {
    let seats = seats(score);
    let further = &seats[score.parts.len()..];
    score
        .parts
        .iter()
        .enumerate()
        .map(|(index, part)| PlayedPart {
            id: part.id,
            stated: part.instrument,
            plays: score.instrument_of(index),
            changes: further
                .iter()
                .filter(|seat| seat.part == index)
                .map(|seat| ((!seat.own).then_some(seat.program), seat.raised))
                .collect(),
        })
        .collect()
}

/// Whether the parts of the score are no longer the ones `had`: others, in
/// another order, one with another instrument, or one that needs other seats,
/// for a change inside the piece or for quarter tones. A name alone does not
/// count for a part's own, whether it reads as another instrument or a rename
/// states the one it read as, since a renamed part goes on with the instrument
/// it has.
fn parts_differ(had: &[PlayedPart], score: &Score) -> bool {
    let now = players(score);
    had.len() != now.len()
        || had.iter().zip(&now).any(|(had, now)| {
            had.id != now.id
                || had.changes != now.changes
                || had.plays != now.plays && (had.stated != now.stated || now.plays.is_none())
        })
}

/// What a run plays, in ids so that it survives an edit.
enum Scope {
    /// The score in its played order.
    Score,
    /// The bars selected, once each in this order, on the staves (part, staff)
    /// they took. An edit drops the bars that are gone.
    Bars {
        measures: Vec<Id>,
        staves: Vec<(Id, Id)>,
    },
}

impl Run {
    /// The moment at `heard`, as what survives an edit.
    fn stopped_at(&self, heard: Tick) -> Option<Stopped> {
        let (near, moment) = self.performance.moment_at(heard)?;
        // Which time the measure is played, for the one a repeat plays twice.
        let pass = self.performance.bars[..near]
            .iter()
            .filter(|bar| bar.measure == moment.measure)
            .count();
        Some(Stopped {
            measure: *self.measures.get(moment.measure)?,
            onset: moment.onset,
            pass,
        })
    }
}

/// Whether the page follows the playhead, and what it takes to tell the
/// user's turning and scrolling from its own.
struct Following {
    /// Whether the page scrolls to the playhead's system.
    on: bool,
    /// The user turned to a page the music is not on, so the page is not
    /// turned back. A scroll does not count: it looks around on the page, and
    /// the next page still comes with the music.
    away: bool,
    /// The page shown when the last frame ended. Only the user changes it
    /// between two frames, because following sets it as it turns the page.
    shown: Option<usize>,
    /// Whether the playhead was on the shown page then. The page is followed
    /// again when the playhead arrives there, not while it is there already,
    /// or a scroll would end at once.
    together: bool,
}

/// What the page draws over itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub playhead: Playhead,
    /// False for the line that marks where the last run stopped.
    pub playing: bool,
    /// Whether the page scrolls to keep the line in view.
    pub follow: bool,
}

/// Where the last run ended, as a moment of the score so that it survives an
/// edit or another view.
struct Stopped {
    measure: Id,
    onset: Beats,
    /// How many times the measure had been played before. A repeat that is
    /// added or removed leaves the moment in the same time through it, or in
    /// the last one there is.
    pass: usize,
}

impl Stopped {
    /// Where `score` has the measure now.
    fn moment(&self, score: &Score) -> Option<Moment> {
        Some(Moment {
            measure: measure_index(score, self.measure)?,
            onset: self.onset,
        })
    }
}

/// The first staff's measure at each index. A measure that is inserted or
/// removed is so in every staff, and a staff that is shorter has no say.
fn measure_ids(score: &Score) -> Vec<Id> {
    let mut ids = Vec::new();
    for staff in score.parts.iter().flat_map(|part| &part.staves) {
        ids.extend(
            staff
                .measures
                .iter()
                .skip(ids.len())
                .map(|measure| measure.id),
        );
    }
    ids
}

/// The index of the measure with `id`, in whichever staff it stands.
fn measure_index(score: &Score, id: Id) -> Option<usize> {
    score
        .parts
        .iter()
        .flat_map(|part| &part.staves)
        .find_map(|staff| staff.measures.iter().position(|measure| measure.id == id))
}

/// The tick of `moment` in the `pass`th time the performance plays its
/// measure, or in the last one it has.
fn place(performance: &Performance, moment: Moment, pass: usize) -> Option<Tick> {
    let mut plays = performance
        .bars
        .iter()
        .enumerate()
        .filter(|(_, bar)| bar.measure == moment.measure)
        .map(|(index, _)| index);
    let near = plays.clone().nth(pass).or_else(|| plays.next_back())?;
    performance.tick_of(moment, near)
}

/// The measures to play, in order. `None` when a run of bars has none left.
fn order(score: &Score, measures: &[Id], scope: &Scope) -> Option<Vec<usize>> {
    match scope {
        Scope::Score => Some(played_order(score)),
        Scope::Bars {
            measures: wanted, ..
        } => {
            let at: HashMap<Id, usize> = measures
                .iter()
                .enumerate()
                .map(|(index, id)| (*id, index))
                .collect();
            let order: Vec<usize> = wanted.iter().filter_map(|id| at.get(id).copied()).collect();
            (!order.is_empty()).then_some(order)
        }
    }
}

/// Whether the staff `(seat, staff)`, a staff of the seat's part, is heard: a
/// part view plays that part alone, and a run of bars only the staves it took.
/// `parts` has the part of each seat.
fn audible(
    score: &Score,
    parts: Vec<usize>,
    view: View,
    scope: &Scope,
) -> impl Fn(usize, usize) -> bool + use<> {
    let alone = match view {
        View::Score => None,
        View::Part(id) => score.parts.iter().position(|part| part.id == id),
    };
    let taken: Option<Vec<(usize, usize)>> = match scope {
        Scope::Score => None,
        Scope::Bars { staves, .. } => Some(
            staves
                .iter()
                .filter_map(|&(part, staff)| {
                    let part = score.parts.iter().position(|other| other.id == part)?;
                    let staff = score.parts[part]
                        .staves
                        .iter()
                        .position(|other| other.id == staff)?;
                    Some((part, staff))
                })
                .collect(),
        ),
    };
    move |seat, staff| {
        let part = parts[seat];
        alone.is_none_or(|only| only == part)
            && taken
                .as_ref()
                .is_none_or(|taken| taken.contains(&(part, staff)))
    }
}

/// What `update` found.
pub struct Update {
    /// The device stopped calling for sound while playing.
    pub failed: Option<PlayError>,
    /// When the player next needs a frame. `None` lets an idle app sleep.
    pub repaint_after: Option<f64>,
}

impl Playback {
    pub fn new(output: Output) -> Self {
        Self {
            player: Player::new(output),
            run: None,
            stopped: None,
            speed: 100,
            muted: HashSet::new(),
            soloed: HashSet::new(),
            seated: None,
        }
    }

    pub fn muted(&self, part: Id) -> bool {
        self.muted.contains(&part)
    }

    pub fn soloed(&self, part: Id) -> bool {
        self.soloed.contains(&part)
    }

    /// Takes effect in the next `update`, which sets the levels.
    pub fn set_muted(&mut self, part: Id, on: bool) {
        if on {
            self.muted.insert(part);
        } else {
            self.muted.remove(&part);
        }
    }

    pub fn set_soloed(&mut self, part: Id, on: bool) {
        if on {
            self.soloed.insert(part);
        } else {
            self.soloed.remove(&part);
        }
    }

    /// Whether a part of the score is muted or soloed, which leaves another
    /// silent.
    pub fn silenced(&self, score: &Score) -> bool {
        score
            .parts
            .iter()
            .any(|part| self.muted(part.id) || self.soloed(part.id))
    }

    /// The part of each seat of the score.
    fn seat_parts(&mut self, session: &Session) -> &[usize] {
        let revision = session.music_revision();
        if self.seated.as_ref().is_none_or(|(at, _)| *at != revision) {
            self.seated = Some((revision, seat_parts(session.score())));
        }
        &self.seated.as_ref().expect("found above").1
    }

    /// Gives the player the level of each seat, which is its part's: the volume
    /// the document keeps, and mute and solo from here. True when the music
    /// that plays has to be set up again for them.
    fn set_levels(&mut self, session: &Session) -> bool {
        self.seat_parts(session);
        let parts = &self.seated.as_ref().expect("found above").1;
        let levels: Vec<Level> = parts
            .iter()
            .map(|&part| {
                let part = session.score().parts[part].id;
                Level {
                    gain_db: session.sound(part).gain_db,
                    mute: self.muted.contains(&part),
                    solo: self.soloed.contains(&part),
                }
            })
            .collect();
        self.player.set_levels(&levels)
    }

    pub fn speed(&self) -> u32 {
        self.speed
    }

    /// Takes effect at once where music plays, in the next `update`.
    pub fn set_speed(&mut self, percent: u32) {
        self.speed = percent.max(1);
    }

    pub fn playing(&self) -> bool {
        self.run.is_some()
    }

    /// Stops what plays, or plays the view shown: from what is `selected`,
    /// else from where it stopped, or from the beginning when `from_start` or
    /// when it ended. A selection is played from again at each Play, since it
    /// is still what the user chose; only Shift+Space ignores it. `now` is the
    /// frame's input time.
    pub fn toggle(
        &mut self,
        session: &Session,
        selected: Option<Selected>,
        from_start: bool,
        now: f64,
    ) -> Result<(), PlayError> {
        // A run that ended or was lost since the last frame is not playing,
        // and its notice is `update`'s to give.
        let playing = self.run.is_some() && matches!(self.player.state(now), State::Playing { .. });
        if playing && !from_start {
            self.stop(now);
            return Ok(());
        }
        self.stop(now);

        let score = session.score();
        let selected = selected.filter(|_| !from_start);
        let measures = measure_ids(score);
        let scope = match &selected {
            Some(Selected::Bars(taken)) => Scope::Bars {
                measures: measures
                    .get(taken.measures.clone())
                    .unwrap_or_default()
                    .to_vec(),
                staves: taken
                    .staves
                    .iter()
                    .filter_map(|&(part, staff)| {
                        let part = score.parts.get(part)?;
                        Some((part.id, part.staves.get(staff)?.id))
                    })
                    .collect(),
            },
            _ => Scope::Score,
        };
        let Some(order) = order(score, &measures, &scope) else {
            return Ok(());
        };
        let performance = perform(score, &order);
        let sounds = sounds(session);
        self.set_levels(session);
        let parts = self.seat_parts(session).to_vec();
        let from = match &selected {
            // The first pass: a note is not in one pass more than another. A
            // measure that is never played leaves the choice to the rule below.
            Some(Selected::From(moment)) => performance.tick_of(moment.clone(), 0),
            Some(Selected::Bars(_)) => Some(0),
            None => None,
        }
        .or_else(|| {
            let stopped = self.stopped.as_ref().filter(|_| !from_start)?;
            place(&performance, stopped.moment(score)?, stopped.pass)
        })
        .unwrap_or(0);
        self.player.play(
            Start {
                performance: &performance,
                sounds: &sounds,
                audible: &audible(score, parts, session.view(), &scope),
                from,
                speed: factor(self.speed),
            },
            now,
        )?;
        self.run = Some(Run {
            performance,
            revision: session.music_revision(),
            view: session.view(),
            speed: self.speed,
            heard: from,
            following: Following {
                on: true,
                away: false,
                shown: None,
                together: false,
            },
            measures,
            scope,
            players: players(score),
        });
        Ok(())
    }

    /// Sounds the notes `ids` of the score shown for a moment, unless the score
    /// plays. A device that cannot be used is the user's own business, not
    /// something to stop a click for, so it goes to stderr.
    pub fn audition(&mut self, session: &Session, ids: &[Id], now: f64) {
        if self.run.is_some() {
            return;
        }
        let score = session.score();
        let notes: Vec<_> = ids.iter().filter_map(|&id| sound_of(score, id)).collect();
        if notes.is_empty() {
            return;
        }
        self.set_levels(session);
        if let Err(error) = self.player.audition(&sounds(session), &notes, now) {
            eprintln!("Could not sound the note: {error}");
        }
    }

    /// The moment the line stands at, and whether the music is playing there.
    fn current(&self, score: &Score) -> Option<(Moment, bool)> {
        match (&self.run, &self.stopped) {
            (Some(run), _) => run
                .performance
                .moment_at(run.heard)
                .map(|(_, moment)| (moment, true)),
            (None, Some(stopped)) => Some((stopped.moment(score)?, false)),
            (None, None) => None,
        }
    }

    /// The line to draw: where the music is, or where it stopped. `None`
    /// where there is no such moment, or the view draws none of it.
    pub fn line(&self, session: &Session) -> Option<Line> {
        let (moment, playing) = self.current(session.score())?;
        Some(Line {
            playhead: session.playhead(moment.measure, moment.onset)?,
            playing,
            follow: self.run.as_ref().is_some_and(|run| run.following.on),
        })
    }

    /// Called every frame before the page is drawn. Turns the page with the
    /// music, until the user turns to another one, and says whether the page
    /// scrolls with it, which a scroll of the user's ends for that page.
    /// `scrolled` is what the page saw since the last frame.
    pub fn follow(&mut self, editor: &mut Editor, scrolled: bool) {
        let Some(run) = &mut self.run else { return };
        let session = editor.doc().session();
        let head = run
            .performance
            .moment_at(run.heard)
            .and_then(|(_, moment)| session.playhead(moment.measure, moment.onset));
        let shown = editor.index();
        let on_shown = head.is_some_and(|head| head.page == shown);
        let following = &mut run.following;
        let turned = following.shown.is_some_and(|before| before != shown);
        if turned {
            // Turning to the page the music is on is not leaving it.
            following.away = !on_shown;
            following.on = on_shown;
        } else if scrolled {
            following.on = false;
        } else if on_shown && !following.together {
            following.away = false;
            following.on = true;
        }
        if let Some(head) = head
            && !following.away
            && head.page != shown
        {
            editor.show(head.page);
            following.on = true;
        }
        following.shown = Some(editor.index());
        following.together = head.is_some_and(|head| head.page == editor.index());
    }

    /// Stops playing and keeps where it stopped.
    fn stop(&mut self, now: f64) {
        if let Some(run) = self.run.take() {
            // Ending at the end of the score leaves nothing to resume.
            let heard = match self.player.state(now) {
                State::Ended => None,
                State::Playing { heard } => Some(heard),
                _ => Some(run.heard),
            };
            self.stopped = heard.and_then(|heard| run.stopped_at(heard));
        }
        self.player.stop();
    }

    /// Stops and closes the device, and forgets where it stopped and what was
    /// muted. For a document that is replaced and for the end of the app.
    pub fn close(&mut self) {
        self.run = None;
        self.stopped = None;
        self.muted.clear();
        self.soloed.clear();
        self.seated = None;
        self.player.close();
    }

    /// Called every frame with the session shown.
    pub fn update(&mut self, session: &Session, now: f64) -> Update {
        let mut failed = None;
        if let Some(run) = &mut self.run {
            match self.player.state(now) {
                State::Playing { heard } => run.heard = heard,
                State::Lost => {
                    self.stopped = run.stopped_at(run.heard);
                    self.run = None;
                    // Lets the next Play open the device again.
                    self.player.stop();
                    failed = Some(PlayError::Stalled);
                }
                State::Ended | State::Stopped => {
                    self.run = None;
                    self.stopped = None;
                }
            }
        }
        // Moved or changed parts would sound other instruments under the
        // music: it stops, and the next Play goes on from here.
        if self.run.as_ref().is_some_and(|run| {
            run.revision != session.music_revision() && parts_differ(&run.players, session.score())
        }) && let Some(run) = self.run.take()
        {
            self.stopped = run.stopped_at(run.heard);
            self.player.stop();
        }
        // Before any `replace`, so that a volume that comes back is there
        // before its notes. True where the music that plays has to be set up
        // again: a drum part's volume is in its notes, and a part that is
        // left out has none.
        let stale = self.set_levels(session);
        if self.run.as_ref().is_some_and(|run| {
            stale
                || run.revision != session.music_revision()
                || run.view != session.view()
                || run.speed != self.speed
        }) {
            failed = self.renew(session, now).err();
        }
        Update {
            failed,
            repaint_after: self.player.poll(now),
        }
    }

    /// Puts the score as it stands under the music, which goes on at the moment
    /// that was heard. A view or a speed alone changes who sounds or how fast;
    /// an edit also makes a new performance. The music stops, and the moment is
    /// kept for the next Play, when the measure is gone, nothing is left to
    /// play, or the player cannot go on with its instruments.
    fn renew(&mut self, session: &Session, now: f64) -> Result<(), PlayError> {
        let Some(run) = self.run.take() else {
            return Ok(());
        };
        let score = session.score();
        let here = run.stopped_at(run.heard);
        let renewed = if run.revision == session.music_revision() {
            Some((run.performance, run.measures, run.heard))
        } else {
            Self::perform_again(&run, session)
        };
        let Some((performance, measures, from)) = renewed else {
            self.stopped = here;
            self.player.stop();
            return Ok(());
        };

        let sounds = sounds(session);
        let parts = self.seat_parts(session).to_vec();
        let kept = self.player.replace(
            Start {
                performance: &performance,
                sounds: &sounds,
                audible: &audible(score, parts, session.view(), &run.scope),
                from,
                speed: factor(self.speed),
            },
            run.heard,
            now,
        );
        match kept {
            Ok(true) => {
                self.run = Some(Run {
                    performance,
                    revision: session.music_revision(),
                    view: session.view(),
                    speed: self.speed,
                    heard: from,
                    following: run.following,
                    measures,
                    scope: run.scope,
                    players: players(score),
                });
                Ok(())
            }
            // The music is over, or the player had stopped it.
            Ok(false) => {
                self.stopped = match self.player.state(now) {
                    State::Ended => None,
                    _ => here,
                };
                Ok(())
            }
            Err(error) => {
                self.stopped = here;
                Err(error)
            }
        }
    }

    /// The score as it stands, performed, and the tick in it of the moment
    /// that `run` hears. `None` where the music cannot go on.
    fn perform_again(run: &Run, session: &Session) -> Option<(Performance, Vec<Id>, Tick)> {
        let score = session.score();
        let measures = measure_ids(score);
        let performance = perform(score, &order(score, &measures, &run.scope)?);
        let here = run.stopped_at(run.heard)?;
        let measure = measures.iter().position(|id| *id == here.measure)?;
        let moment = Moment {
            measure,
            onset: here.onset,
        };
        let from = place(&performance, moment, here.pass)?;
        Some((performance, measures, from))
    }
}

fn factor(percent: u32) -> f64 {
    f64::from(percent) / 100.0
}

/// What plays each seat. The sound the document keeps for a part was chosen for
/// its own instrument, so only the seats of that take it.
fn sounds(session: &Session) -> Vec<PartSound> {
    let score = session.score();
    seats(score)
        .into_iter()
        .map(|seat| {
            let chosen = seat
                .own
                .then(|| session.sound(score.parts[seat.part].id).program)
                .flatten();
            PartSound {
                program: chosen.unwrap_or(seat.program),
                raised: seat.raised,
            }
        })
        .collect()
}
