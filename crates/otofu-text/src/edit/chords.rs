use super::Editing;
use super::blocks::Block;
use super::directions::{hang, take_direction};
use crate::build::{self};
use crate::finding::Finding;
use crate::place;
use otofu_model::{DirectionKind, Harmony};

impl Editing {
    /// The chord name lines of the script.
    pub(super) fn chords(&mut self, blocks: &[Block]) {
        for block in blocks {
            for &(at, chords, line) in &block.chords {
                let staff = (at.part, at.staff);
                let bar = block.bar;
                if !self.reaches(staff, bar) {
                    let finding = Finding::error("bar-unknown", "this staff has no such bar");
                    self.fail(finding, bar, staff, 1, line);
                    continue;
                }
                let shown = self.written.bars[bar]
                    .chords
                    .get(&staff)
                    .cloned()
                    .unwrap_or_default();
                // A name is the same written as `show` writes it, which parsing
                // it again need not give back, or spelled another way.
                let spelled = |name: &str| {
                    Harmony::parse(name).map_or_else(|| name.to_string(), |harmony| harmony.typed())
                };
                let mut gone = shown;
                let mut wanted = chords.to_vec();
                for exact in [true, false] {
                    wanted.retain(|chord| {
                        let found = gone.iter().position(|held| {
                            held.beat == chord.beat
                                && match exact {
                                    true => held.name == chord.name,
                                    false => spelled(&held.name) == spelled(&chord.name),
                                }
                        });
                        found.map(|at| gone.remove(at)).is_none()
                    });
                }
                let time = self.time(staff, bar);
                let beat_type = i64::from(time.beat_type().max(1));
                let length = self.length(bar, &time);
                for chord in gone {
                    let measure = &mut self.next.parts[at.part].staves[at.staff].measures[bar];
                    let moment = (chord.beat - 1) / beat_type;
                    take_direction(measure, &time, moment, |kind| {
                        matches!(kind, DirectionKind::Harmony(harmony)
                            if harmony.typed() == chord.name)
                    });
                }
                for chord in wanted {
                    let moment = (chord.beat - 1) / beat_type;
                    let harmony = Harmony::parse(&chord.name);
                    let finding = match &harmony {
                        None => Some(Finding::error(
                            "chord-name",
                            format!(
                                "\"{}\" is no chord name; write them as C, Am7, F#m7(b5), G7/B \
                                 or N.C.",
                                chord.name
                            ),
                        )),
                        Some(_) if moment >= length => Some(Finding::error(
                            "beat-range",
                            format!(
                                "{}@{} is past the bar",
                                chord.name,
                                place::beat_number(chord.beat)
                            ),
                        )),
                        Some(_) => None,
                    };
                    if let Some(finding) = finding {
                        self.fail(finding, bar, staff, 1, line);
                        continue;
                    }
                    if let Some(harmony) = harmony {
                        let measure = &mut self.next.parts[at.part].staves[at.staff].measures[bar];
                        let mark = build::direction(DirectionKind::Harmony(harmony));
                        hang(measure, &time, None, moment, mark, usize::MAX);
                    }
                }
            }
        }
    }
}
