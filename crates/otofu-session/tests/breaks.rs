//! System and page breaks put on and taken off selected bars, in the score and
//! in a part of its own.

use otofu_document::Document;
use otofu_engrave::layout::SystemLayout;
use otofu_engrave::{EngraveOptions, Parts};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Break, Chord, Command, Duration, Event, Measure, NoteValue, Part, Pitch, Rest, Score, Staff,
    Step, Voice,
};
use otofu_session::{BarAt, BarChange, BarMarks, BarRange, Session, View};

fn font() -> Option<SmuflFont> {
    let assets = otofu_font::assets_dir()?;
    Some(SmuflFont::load_bravura(&assets).expect("assets are there but unreadable"))
}

macro_rules! font_or_skip {
    () => {
        match font() {
            Some(font) => font,
            None => {
                eprintln!("skipping: no music font assets; run scripts/fetch-assets.sh");
                return;
            }
        }
    };
}

const BARS: usize = 12;

/// Every line of the marked score holds this many bars.
const MARKED: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Setting {
    /// The score view of a score without a break.
    Unbroken,
    /// The score view of a score whose every line starts at a mark.
    Marked,
    /// The second part on its own.
    Part,
}

const SETTINGS: [Setting; 3] = [Setting::Unbroken, Setting::Marked, Setting::Part];

impl Setting {
    /// The part the selection is made on.
    fn part(self) -> usize {
        usize::from(self == Setting::Part)
    }

    /// What each part's bar holds where the shown view has `kind` there.
    fn written(self, kind: Option<Break>) -> [Held; 2] {
        match self {
            Setting::Part => [(None, None, None), (None, kind, None)],
            _ => [(kind, None, None); 2],
        }
    }

    /// Writes `kind` on a bar, in the field the view of this setting reads.
    fn mark(self, score: &mut Score, part: usize, bar: usize, kind: Break) {
        let measure = &mut score.parts[part].staves[0].measures[bar];
        match self {
            Setting::Part => measure.part_break = Some(kind),
            _ => measure.system_break = Some(kind),
        }
    }

    /// [`Setting::mark`] on every staff the view writes.
    fn mark_all(self, score: &mut Score, bar: usize, kind: Break) {
        for part in usize::from(self == Setting::Part)..2 {
            self.mark(score, part, bar, kind);
        }
    }
}

/// System break, part break and staff size of one bar.
type Held = (Option<Break>, Option<Break>, Option<u16>);

/// Two parts of one staff each, a whole note in every bar.
fn piece() -> Score {
    let measures = || {
        (1..=BARS as u32)
            .map(|number| {
                let mut measure = Measure::new(number);
                let mut voice = Voice::new(1);
                voice.events.push(Event::Chord(Chord::single(
                    Pitch::new(Step::C, 0, 5),
                    Duration::new(NoteValue::Whole),
                )));
                measure.voices.push(voice);
                measure
            })
            .collect()
    };
    let mut score = Score {
        parts: (1..=2)
            .map(|at| Part {
                source_id: format!("P{at}"),
                staves: vec![Staff::new(measures())],
                ..Part::default()
            })
            .collect(),
        ..Score::default()
    };
    score.assign_ids();
    score
}

/// A session showing what `setting` says, `prepare` having had its say on the
/// score first.
fn opened(setting: Setting, font: SmuflFont, prepare: impl FnOnce(&mut Score)) -> Session {
    let mut score = piece();
    if setting == Setting::Marked {
        for bar in (MARKED..BARS).step_by(MARKED) {
            setting.mark_all(&mut score, bar, Break::System);
        }
    }
    prepare(&mut score);
    let id = score.parts[1].id;
    let document = Document::new(score, EngraveOptions::default());
    let mut session = Session::open(document, font, Box::new(NominalText));
    if setting == Setting::Part {
        session.set_view(View::Part(id)).expect("a part");
    }
    session
}

/// Bars `first` to `last` of the top staff of `part`.
fn range(part: usize, first: usize, last: usize) -> BarRange {
    let bar = |measure| BarAt {
        part,
        staff: 0,
        measure,
    };
    BarRange {
        from: bar(first),
        to: bar(last),
        stack: false,
    }
}

fn json(session: &Session) -> String {
    serde_json::to_string(session.score()).expect("a score is writable")
}

/// Makes `change`, and checks that one Undo takes all of it back and one Redo
/// makes it again. Answers whether there was anything to change.
fn step(session: &mut Session, range: BarRange, change: BarChange) -> bool {
    let before = json(session);
    let edit = session
        .change_bars(&range, change)
        .expect("the bars are drawn");
    assert_eq!(edit.select, Some(range));
    // As a front end does: an empty batch would still be a step to undo.
    if edit.commands.is_empty() {
        return false;
    }
    session.apply(edit.commands).expect("the batch applies");
    let after = json(session);
    assert_ne!(after, before);
    session.undo().expect("a step to undo");
    assert_eq!(json(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(json(session), after);
    true
}

fn marks(session: &Session, range: BarRange) -> BarMarks {
    session.bar_marks(&range).expect("drawn")
}

/// The system, page and clearing fields of the marks, in that order.
fn ticks(session: &Session, range: BarRange) -> (bool, bool, bool) {
    let marks = marks(session, range);
    (marks.system_break, marks.page_break, marks.clears_breaks)
}

fn held(session: &Session, bar: usize) -> [Held; 2] {
    [0, 1].map(|part| {
        let measure = &session.score().parts[part].staves[0].measures[bar];
        (measure.system_break, measure.part_break, measure.staff_size)
    })
}

fn first_bar(system: &SystemLayout) -> usize {
    let measure = system
        .staves
        .iter()
        .find_map(|staff| staff.measures.first());
    measure.expect("a system with bars").index
}

/// The first bar of every system drawn.
fn lines(session: &Session) -> Vec<usize> {
    let pages = &session.layout().pages;
    pages
        .iter()
        .flat_map(|page| &page.systems)
        .map(first_bar)
        .collect()
}

fn opens_system(session: &Session, bar: usize) -> bool {
    lines(session).contains(&bar)
}

/// Whether `bar` is the first of a page after the first.
fn opens_page(session: &Session, bar: usize) -> bool {
    let pages = session.layout().pages.iter().skip(1);
    pages
        .filter_map(|page| page.systems.first())
        .any(|system| first_bar(system) == bar)
}

#[test]
fn a_break_is_put_on_switched_and_taken_off() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let opening = json(&session);
        let part = setting.part();
        if setting == Setting::Marked {
            let marked: Vec<usize> = (0..BARS).step_by(MARKED).collect();
            assert_eq!(lines(&session), marked);
        }
        // Mid-line, and selected from a later bar back to it.
        let bar = 7;
        let chosen = range(part, bar + 2, bar);
        let one = range(part, bar, bar);
        assert!(!opens_system(&session, bar), "{setting:?}");
        assert!(marks(&session, one).takes_break);
        assert_eq!(ticks(&session, one), (false, false, false), "{setting:?}");
        let after = held(&session, bar + 1);

        let check = |session: &Session, kind: Break| {
            assert_eq!(held(session, bar), setting.written(Some(kind)));
            assert_eq!(held(session, bar + 1), after, "only the first bar");
            assert!(opens_system(session, bar), "{setting:?}");
            assert_eq!(opens_page(session, bar), kind == Break::Page);
            let page = kind == Break::Page;
            assert_eq!(ticks(session, one), (!page, page, true), "{setting:?}");
        };
        let off = |session: &Session| {
            assert_eq!(json(session), opening, "{setting:?}");
            assert!(!opens_system(session, bar));
            assert_eq!(ticks(session, one), (false, false, false));
        };

        assert!(step(&mut session, chosen, BarChange::SystemBreak));
        check(&session, Break::System);
        assert!(step(&mut session, chosen, BarChange::PageBreak));
        check(&session, Break::Page);
        assert!(step(&mut session, chosen, BarChange::SystemBreak));
        check(&session, Break::System);
        assert!(step(&mut session, chosen, BarChange::SystemBreak));
        off(&session);
        assert!(step(&mut session, chosen, BarChange::PageBreak));
        check(&session, Break::Page);
        assert!(step(&mut session, chosen, BarChange::PageBreak));
        off(&session);

        // A mark the score came with.
        if setting == Setting::Marked {
            let marked = range(part, 8, 8);
            assert_eq!(ticks(&session, marked), (true, false, true));
            assert!(step(&mut session, marked, BarChange::SystemBreak));
            assert_eq!(held(&session, 8), setting.written(None));
            assert!(!opens_system(&session, 8));
        }
    }
}

#[test]
fn clearing_takes_every_break_off_the_selected_bars() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |score| {
            setting.mark_all(score, 5, Break::Page);
            setting.mark_all(score, 7, Break::System);
            setting.mark_all(score, 9, Break::Never);
            setting.mark_all(score, 11, Break::System);
        });
        let part = setting.part();
        let chosen = range(part, 3, 9);
        assert!(opens_page(&session, 5), "{setting:?}");
        assert!(opens_system(&session, 7));
        assert!(marks(&session, chosen).clears_breaks);
        let outside = [2, 10, 11].map(|bar| held(&session, bar));
        let inside = |session: &Session| {
            lines(session)
                .iter()
                .filter(|&&bar| (3..=9).contains(&bar))
                .count()
        };
        let before = inside(&session);

        assert!(step(&mut session, chosen, BarChange::ClearBreaks));
        for bar in 3..=9 {
            assert_eq!(held(&session, bar), setting.written(None), "bar {bar}");
        }
        assert_eq!([2, 10, 11].map(|bar| held(&session, bar)), outside);
        assert!(!opens_page(&session, 5), "{setting:?}");
        assert!(inside(&session) < before, "{setting:?}");
        assert!(!marks(&session, chosen).clears_breaks);
        assert!(!step(&mut session, chosen, BarChange::ClearBreaks));
    }
}

#[test]
fn bar_1_holds_no_break() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let part = setting.part();
        for chosen in [range(part, 0, 0), range(part, 3, 0)] {
            assert!(!marks(&session, chosen).takes_break, "{setting:?}");
            assert!(!step(&mut session, chosen, BarChange::SystemBreak));
            assert!(!step(&mut session, chosen, BarChange::PageBreak));
        }
        let alone = range(part, 0, 0);
        assert!(!step(&mut session, alone, BarChange::ClearBreaks));
        assert!(marks(&session, range(part, 1, 1)).takes_break);
        assert!(session.undo().is_none());
    }
}

#[test]
fn a_staff_size_starts_a_page_only_in_the_score() {
    for setting in SETTINGS {
        // One staff's size is enough to start the page.
        let mut session = opened(setting, font_or_skip!(), |score| {
            for part in &mut score.parts {
                part.staves[0].measures[0].staff_size = Some(10000);
            }
            score.parts[1].staves[0].measures[7].staff_size = Some(9000);
        });
        let part = setting.part();
        let one = range(part, 7, 7);
        let sizes = |session: &Session, bar| held(session, bar).map(|(.., size)| size);
        let opening = [Some(10000); 2];
        let sized = [None, Some(9000)];

        if setting == Setting::Part {
            assert_eq!(ticks(&session, one), (false, false, false));
            assert!(step(&mut session, one, BarChange::PageBreak));
            assert_eq!(held(&session, 7)[1], (None, Some(Break::Page), Some(9000)));
            assert!(step(&mut session, one, BarChange::ClearBreaks));
            assert_eq!(sizes(&session, 7), sized);
            assert_eq!(sizes(&session, 0), opening);
            continue;
        }

        assert_eq!(ticks(&session, one), (false, true, true), "{setting:?}");
        assert!(opens_page(&session, 7));

        assert!(step(&mut session, one, BarChange::PageBreak));
        assert_eq!(held(&session, 7), setting.written(None));
        assert_eq!(ticks(&session, one), (false, false, false));
        assert!(!opens_page(&session, 7), "{setting:?}");
        session.undo().expect("the step just made");
        assert_eq!(sizes(&session, 7), sized);

        assert!(step(&mut session, one, BarChange::SystemBreak));
        assert_eq!(held(&session, 7), setting.written(Some(Break::System)));
        assert!(opens_system(&session, 7));
        assert!(!opens_page(&session, 7));
        session.undo().expect("the step just made");

        let first = range(part, 0, 0);
        assert!(!marks(&session, first).clears_breaks, "the opening size");
        assert!(step(
            &mut session,
            range(part, 0, 7),
            BarChange::ClearBreaks
        ));
        assert_eq!(sizes(&session, 0), opening);
        assert_eq!(held(&session, 7), setting.written(None));
        assert!(!opens_page(&session, 7));
    }
}

#[test]
fn a_part_and_the_score_keep_their_breaks_apart() {
    let mut session = opened(Setting::Unbroken, font_or_skip!(), |_| {});
    let ids = [0, 1].map(|part| session.score().parts[part].id);
    let views = [View::Score, View::Part(ids[0]), View::Part(ids[1])];
    let drawn = |session: &mut Session| {
        views.map(|view| {
            session.set_view(view).expect("a view of the score");
            lines(session)
        })
    };
    let [score, first, second] = drawn(&mut session);

    session.set_view(views[1]).expect("a part");
    let one = range(0, 7, 7);
    assert!(step(&mut session, one, BarChange::PageBreak));
    assert_eq!(
        held(&session, 7),
        [(None, Some(Break::Page), None), (None, None, None)]
    );
    assert!(opens_page(&session, 7));
    let broken = lines(&session);
    assert_ne!(broken, first);
    session.set_view(views[2]).expect("a part");
    assert_eq!(ticks(&session, range(1, 7, 7)), (false, false, false));
    session.set_view(views[0]).expect("the score");
    assert_eq!(ticks(&session, one), (false, false, false));
    assert_eq!(drawn(&mut session), [score, broken.clone(), second.clone()]);

    session.set_view(views[0]).expect("the score");
    let other = range(0, 5, 5);
    assert!(step(&mut session, other, BarChange::SystemBreak));
    assert!(opens_system(&session, 5));
    let shown = lines(&session);
    session.set_view(views[1]).expect("a part");
    assert_eq!(ticks(&session, other), (false, false, false));
    assert_eq!(drawn(&mut session), [shown, broken, second]);

    // Clearing in one view leaves the other's.
    session.set_view(views[0]).expect("the score");
    let all = range(0, 0, BARS - 1);
    assert!(step(&mut session, all, BarChange::ClearBreaks));
    assert_eq!(held(&session, 5), [(None, None, None); 2]);
    assert_eq!(held(&session, 7)[0], (None, Some(Break::Page), None));
}

/// The view decides what is written, not which parts it lists.
#[test]
fn a_score_view_listing_one_part_marks_every_part() {
    let font = font_or_skip!();
    let score = piece();
    let options = EngraveOptions {
        parts: Parts::Only(vec![score.parts[0].id]),
        ..EngraveOptions::default()
    };
    let document = Document::new(score, options);
    let mut session = Session::open(document, font, Box::new(NominalText));

    let one = range(0, 7, 7);
    assert!(step(&mut session, one, BarChange::SystemBreak));
    assert_eq!(held(&session, 7), [(Some(Break::System), None, None); 2]);
    assert!(opens_system(&session, 7));
}

#[test]
fn any_staff_counts_and_a_break_replaces_never() {
    for setting in [Setting::Unbroken, Setting::Part] {
        let mut session = opened(setting, font_or_skip!(), |score| {
            for bar in 5..=7 {
                setting.mark_all(score, bar, Break::Never);
            }
        });
        let one = range(setting.part(), 6, 6);
        assert_eq!(ticks(&session, one), (false, false, true));
        for change in [BarChange::SystemBreak, BarChange::PageBreak] {
            let kind = match change {
                BarChange::SystemBreak => Break::System,
                _ => Break::Page,
            };
            assert!(step(&mut session, one, change));
            assert_eq!(held(&session, 6), setting.written(Some(kind)));
            // The rest of the run stays.
            for bar in [5, 7] {
                assert_eq!(held(&session, bar), setting.written(Some(Break::Never)));
            }
            assert!(step(&mut session, one, change));
            assert_eq!(held(&session, 6), setting.written(None));
        }
    }

    let setting = Setting::Unbroken;
    for (other, ticked) in [
        (Break::Never, (true, false, true)),
        (Break::Page, (false, true, true)),
    ] {
        let mut session = opened(setting, font_or_skip!(), |score| {
            setting.mark(score, 0, 7, Break::System);
            setting.mark(score, 1, 7, other);
        });
        let one = range(0, 7, 7);
        assert_eq!(ticks(&session, one), ticked);
        let change = match other {
            Break::Page => BarChange::PageBreak,
            _ => BarChange::SystemBreak,
        };
        assert!(step(&mut session, one, change));
        assert_eq!(held(&session, 7), setting.written(None));
    }
}

#[test]
fn a_gathered_rest_counts_as_all_its_bars() {
    let setting = Setting::Part;
    let mut session = opened(setting, font_or_skip!(), |score| {
        for measure in &mut score.parts[1].staves[0].measures[4..9] {
            let event = &mut measure.voices[0].events[0];
            let mut rest = Rest::new(Duration::Measure);
            rest.id = event.id();
            *event = Event::Rest(rest);
        }
    });
    // Named by a bar inside the rest, the toggle acts on the rest's first.
    let inside = range(1, 6, 6);
    assert!(step(&mut session, inside, BarChange::SystemBreak));
    assert_eq!(held(&session, 4), setting.written(Some(Break::System)));
    assert_eq!(held(&session, 6), setting.written(None));
    assert!(opens_system(&session, 4));
    assert_eq!(ticks(&session, inside), (true, false, true));

    let commands = vec![Command::SetMeasureLayout {
        measure: session.score().parts[1].staves[0].measures[7].id,
        system_break: None,
        part_break: Some(Break::Never),
        staff_size: None,
    }];
    session.apply(commands).expect("the batch applies");
    assert!(step(&mut session, inside, BarChange::ClearBreaks));
    for bar in [4, 7] {
        assert_eq!(held(&session, bar), setting.written(None), "bar {bar}");
    }
}
