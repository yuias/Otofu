//! Playing the score shown: what the player was started with, and where it
//! stopped.

use otofu_audio::{Output, PlayError, Player, Start, State};
use otofu_playback::{Moment, PartSound, Performance, Tick, part_sound, perform, played_order};
use otofu_session::{Session, View};

/// The player and what the app remembers about it.
pub struct Playback {
    player: Player,
    run: Option<Run>,
    stopped: Option<Stopped>,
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

    /// Stops what plays, or plays the view shown: from where it stopped, or
    /// from the beginning when `from_start` or when it ended. `now` is the
    /// frame's input time.
    pub fn toggle(
        &mut self,
        session: &Session,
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
        let performance = perform(score, &played_order(score));
        let sounds: Vec<PartSound> = (0..score.parts.len())
            .map(|part| part_sound(score, part))
            .collect();
        let alone = match session.view() {
            View::Score => None,
            View::Part(id) => score.parts.iter().position(|part| part.id == id),
        };
        let from = match (&self.stopped, from_start) {
            (Some(stopped), false) => performance
                .tick_of(stopped.moment.clone(), stopped.near)
                .unwrap_or(0),
            _ => 0,
        };
        self.player.play(
            Start {
                performance: &performance,
                sounds: &sounds,
                audible: &|part, _| alone.is_none_or(|only| only == part),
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
        });
        Ok(())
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
