//! Playing the score shown: what the player was started with, and where it
//! stopped.

use otofu_audio::{Output, PlayError, Player, Start, State};
use otofu_playback::{Moment, PartSound, Performance, Tick, part_sound, perform, played_order};
use otofu_session::{BarsTaken, Playhead, Session, View};

use crate::editor::Editor;

/// The player and what the app remembers about it.
pub struct Playback {
    player: Player,
    run: Option<Run>,
    stopped: Option<Stopped>,
}

/// What the user selected that a Play starts from.
#[derive(Debug, Clone, PartialEq)]
pub enum Selected {
    /// The earliest of the selected notes, marks and rests, to the end.
    From(Moment),
    /// Selected bars, once and straight through, on the staves they take.
    Bars(BarsTaken),
}

/// What plays now. The performance is only valid for the revision and view it
/// was made for, so an edit, an undo or another view ends the run instead of
/// each command having to.
struct Run {
    performance: Performance,
    revision: u64,
    view: View,
    /// The last tick heard, for a device that is lost before it can be asked.
    heard: Tick,
    following: Following,
}

/// Whether the page follows the playhead, and what it takes to tell the
/// user's turning and scrolling from its own.
struct Following {
    on: bool,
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
/// edit or another view. `near` is the played bar, which picks the pass of a
/// repeated measure.
struct Stopped {
    moment: Moment,
    near: usize,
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
        }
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
        let order = match &selected {
            Some(Selected::Bars(taken)) => taken.measures.clone().collect(),
            _ => played_order(score),
        };
        let performance = perform(score, &order);
        let sounds: Vec<PartSound> = (0..score.parts.len())
            .map(|part| part_sound(score, part))
            .collect();
        let alone = match session.view() {
            View::Score => None,
            View::Part(id) => score.parts.iter().position(|part| part.id == id),
        };
        let from = match &selected {
            // The first pass: a note is not in one pass more than another. A
            // measure that is never played leaves the choice to the rule below.
            Some(Selected::From(moment)) => performance.tick_of(moment.clone(), 0),
            Some(Selected::Bars(_)) => Some(0),
            None => None,
        }
        .or_else(|| {
            let stopped = self.stopped.as_ref().filter(|_| !from_start)?;
            performance.tick_of(stopped.moment.clone(), stopped.near)
        })
        .unwrap_or(0);
        let staves = match &selected {
            Some(Selected::Bars(taken)) => Some(&taken.staves),
            _ => None,
        };
        self.player.play(
            Start {
                performance: &performance,
                sounds: &sounds,
                audible: &|part, staff| {
                    alone.is_none_or(|only| only == part)
                        && staves.is_none_or(|taken| taken.contains(&(part, staff)))
                },
                from,
                speed: 1.0,
            },
            now,
        )?;
        self.run = Some(Run {
            performance,
            revision: session.revision(),
            view: session.view(),
            heard: from,
            following: Following {
                on: true,
                shown: None,
                together: false,
            },
        });
        Ok(())
    }

    /// The moment the line stands at, and whether the music is playing there.
    fn current(&self) -> Option<(Moment, bool)> {
        match (&self.run, &self.stopped) {
            (Some(run), _) => run
                .performance
                .moment_at(run.heard)
                .map(|(_, moment)| (moment, true)),
            (None, Some(stopped)) => Some((stopped.moment.clone(), false)),
            (None, None) => None,
        }
    }

    /// The line to draw: where the music is, or where it stopped. `None`
    /// where there is no such moment, or the view draws none of it.
    pub fn line(&self, session: &Session) -> Option<Line> {
        let (moment, playing) = self.current()?;
        Some(Line {
            playhead: session.playhead(moment.measure, moment.onset)?,
            playing,
            follow: self.run.as_ref().is_some_and(|run| run.following.on),
        })
    }

    /// Called every frame before the page is drawn. Shows the playhead's page
    /// while following, and ends the following when the user turned the page
    /// or scrolled since the last frame. `scrolled` is what the page saw.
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
        if scrolled {
            following.on = false;
        } else if turned {
            // Turning to the page the music is on is not leaving it.
            following.on = on_shown;
        } else if on_shown && !following.together {
            following.on = true;
        }
        if let (true, Some(head)) = (following.on, head)
            && head.page != shown
        {
            editor.show(head.page);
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
            self.stopped = heard
                .and_then(|heard| run.performance.moment_at(heard))
                .map(|(near, moment)| Stopped { moment, near });
        }
        self.player.stop();
    }

    /// Stops and closes the device, and forgets where it stopped. For a
    /// document that is replaced and for the end of the app.
    pub fn close(&mut self) {
        self.run = None;
        self.stopped = None;
        self.player.close();
    }

    /// Called every frame with the session shown.
    pub fn update(&mut self, session: &Session, now: f64) -> Update {
        let mut failed = None;
        if self
            .run
            .as_ref()
            .is_some_and(|run| run.revision != session.revision() || run.view != session.view())
        {
            self.stop(now);
        }
        if let Some(run) = &mut self.run {
            match self.player.state(now) {
                State::Playing { heard } => run.heard = heard,
                State::Lost => {
                    self.stopped = run
                        .performance
                        .moment_at(run.heard)
                        .map(|(near, moment)| Stopped { moment, near });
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
        Update {
            failed,
            repaint_after: self.player.poll(now),
        }
    }
}
