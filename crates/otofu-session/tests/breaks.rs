//! System and page breaks put on and taken off selected bars, in the score and
//! in a part of its own, what other edits make of them, bars moved between
//! systems or held on one, and the signs shown for all that.

use otofu_document::Document;
use otofu_engrave::layout::SystemLayout;
use otofu_engrave::layout::{MarkKind, MarkRole};
use otofu_engrave::{EngraveOptions, HideEmptyStaves, Parts};
use otofu_font::{NominalText, SmuflFont};
use otofu_model::{
    Barline, Break, Chord, Command, Duration, Event, Id, Instrument, Key, Measure, NameLanguage,
    NoteValue, Part, Pitch, Rest, Score, Staff, Step, Voice,
};
use otofu_session::{
    BarAt, BarChange, BarMarks, BarRange, BarRefusal, BreakKind, PartEdit, Session, View,
};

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

/// The bars of one staff, a whole note in each.
fn measures(len: usize) -> Vec<Measure> {
    (1..=len as u32)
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
}

/// Two parts of one staff each, a whole note in every bar.
fn piece() -> Score {
    piece_of(BARS)
}

fn piece_of(len: usize) -> Score {
    let mut score = Score {
        parts: (1..=2)
            .map(|at| Part {
                source_id: format!("P{at}"),
                staves: vec![Staff::new(measures(len))],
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
    opened_at(setting, BARS, font, prepare)
}

/// [`opened`] over `len` bars.
fn opened_at(
    setting: Setting,
    len: usize,
    font: SmuflFont,
    prepare: impl FnOnce(&mut Score),
) -> Session {
    let mut score = piece_of(len);
    if setting == Setting::Marked {
        for bar in (MARKED..len).step_by(MARKED) {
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

/// The two fields a break is kept in, each as the view that reads it.
const FIELDS: [Setting; 2] = [Setting::Unbroken, Setting::Part];

/// Breaks by the bar that holds them.
type Marks = &'static [(usize, Break)];

/// A session on a score holding `marks` in the field of `setting`.
fn marked(setting: Setting, font: SmuflFont, marks: Marks) -> Session {
    opened(setting, font, |score| {
        for &(bar, kind) in marks {
            setting.mark_all(score, bar, kind);
        }
    })
}

/// Checks that the score has `len` bars, which hold `marks` in the field of
/// `setting` and no other break.
fn assert_breaks(session: &Session, setting: Setting, len: usize, marks: Marks) {
    assert_eq!(session.score().measure_count(), len);
    for bar in 0..len {
        let kind = marks
            .iter()
            .find(|&&(at, _)| at == bar)
            .map(|&(_, kind)| kind);
        let found = held(session, bar).map(|(system, part, _)| (system, part));
        let expected = setting
            .written(kind)
            .map(|(system, part, _)| (system, part));
        assert_eq!(found, expected, "{setting:?} bar {bar} of {marks:?}");
    }
}

/// Checks that one Undo takes back all that was done since the score read
/// `before`, and leaves it done.
fn undoes(session: &mut Session, before: &str) {
    let after = json(session);
    assert_ne!(after, before);
    session.undo().expect("a step to undo");
    assert_eq!(json(session), before);
    session.redo().expect("a step to redo");
    assert_eq!(json(session), after);
}

fn applied(session: &mut Session, commands: Vec<Command>) {
    let before = json(session);
    session.apply(commands).expect("the batch applies");
    undoes(session, &before);
}

#[test]
fn removing_bars_gives_the_bar_after_the_strongest_break() {
    use Break::{Never, Page, System};
    // The breaks held, the first and last bar removed, the breaks left.
    let cases: [(Marks, usize, usize, Marks); 6] = [
        // Over a `Never` of the bar after.
        (&[(4, System), (5, Never)], 4, 4, &[(4, System)]),
        // A page break before the system break of the bar after.
        (&[(4, Page), (5, System)], 4, 4, &[(4, Page)]),
        // The strongest of those that go, not the last.
        (&[(4, Page), (5, System)], 4, 5, &[(4, Page)]),
        // `Never` is not handed on, and stays where no break lands.
        (
            &[(4, System), (5, Never), (6, Never), (7, Never)],
            5,
            5,
            &[(4, System), (5, Never), (6, Never)],
        ),
        // The bar that becomes the first holds neither.
        (&[(1, Page), (2, Never)], 0, 1, &[]),
        (&[(1, Page)], 0, 0, &[]),
    ];
    for setting in FIELDS {
        for (marks, first, last, left) in cases {
            let mut session = marked(setting, font_or_skip!(), marks);
            let chosen = range(setting.part(), first, last);
            let edit = session.remove_bars(&chosen).expect("some bars stay");
            applied(&mut session, edit.commands);
            assert_breaks(&session, setting, BARS - (last + 1 - first), left);
        }
    }
}

/// A kept system from the fifth bar to the seventh, and a line after it.
const KEPT: Marks = &[
    (4, Break::System),
    (5, Break::Never),
    (6, Break::Never),
    (7, Break::Page),
];

fn inserted(setting: Setting, font: SmuflFont, chosen: (usize, usize), after: bool) -> Session {
    let mut session = marked(setting, font, KEPT);
    let chosen = range(setting.part(), chosen.0, chosen.1);
    let edit = session.insert_bars(&chosen, after).expect("drawn");
    applied(&mut session, edit.commands);
    session
}

#[test]
fn a_bar_put_into_a_kept_system_stays_on_it() {
    use Break::{Never, Page, System};
    for setting in FIELDS {
        let session = inserted(setting, font_or_skip!(), (5, 5), false);
        let left: Marks = &[(4, System), (5, Never), (6, Never), (7, Never), (8, Page)];
        assert_breaks(&session, setting, BARS + 1, left);

        let session = inserted(setting, font_or_skip!(), (4, 5), true);
        let left: Marks = &[
            (4, System),
            (5, Never),
            (6, Never),
            (7, Never),
            (8, Never),
            (9, Page),
        ];
        assert_breaks(&session, setting, BARS + 2, left);
    }
}

#[test]
fn bars_put_before_a_line_leave_the_break_where_it_is() {
    use Break::{Never, Page, System};
    for setting in FIELDS {
        // Before the page break, at the end of the kept system.
        let session = inserted(setting, font_or_skip!(), (6, 6), true);
        let left: Marks = &[(4, System), (5, Never), (6, Never), (8, Page)];
        assert_breaks(&session, setting, BARS + 1, left);

        // Before the system break that starts it.
        let session = inserted(setting, font_or_skip!(), (4, 4), false);
        let left: Marks = &[(5, System), (6, Never), (7, Never), (8, Page)];
        assert_breaks(&session, setting, BARS + 1, left);
    }
}

#[test]
fn bars_put_before_the_first_give_it_no_break() {
    use Break::{Never, System};
    for setting in FIELDS {
        let mut session = opened(setting, font_or_skip!(), |score| {
            setting.mark_all(score, 1, Never);
            setting.mark_all(score, 2, System);
            // Moves to the new first bar, by a command of its own.
            for part in &mut score.parts {
                part.staves[0].measures[0].staff_size = Some(9000);
            }
        });
        let chosen = range(setting.part(), 0, 1);
        let edit = session.insert_bars(&chosen, false).expect("drawn");
        applied(&mut session, edit.commands);
        assert_breaks(&session, setting, BARS + 2, &[(3, Never), (4, System)]);
        assert_eq!(held(&session, 0)[0].2, Some(9000));
        assert_eq!(held(&session, 2)[0].2, None);
    }
}

/// Cut is a copy and then Delete, which empties the bars.
#[test]
fn a_cut_leaves_every_break_where_it_was() {
    use Break::{Never, Page, System};
    const MARKS: Marks = &[(4, Page), (5, Never), (6, System)];
    for setting in FIELDS {
        let mut session = marked(setting, font_or_skip!(), MARKS);
        let chosen = range(setting.part(), 4, 6);
        session.copy_bars(&chosen).expect("drawn");
        let ids: Vec<Id> = session.score().parts[setting.part()].staves[0].measures[4..=6]
            .iter()
            .flat_map(|bar| &bar.voices[0].events)
            .map(Event::id)
            .collect();
        let commands = session.deletion(&ids).expect("something to delete");
        applied(&mut session, commands);
        let emptied = &session.score().parts[setting.part()].staves[0].measures[5];
        assert!(matches!(emptied.voices[0].events[..], [Event::Rest(_)]));
        assert_breaks(&session, setting, BARS, MARKS);
    }
}

#[test]
fn pasted_bars_bring_no_break_and_leave_those_of_their_place() {
    use Break::{Never, Page, System};
    const SOURCE: Marks = &[(1, Page), (2, Never), (3, System), (6, System), (7, Never)];
    const OTHER: Marks = &[(5, Page), (6, Never)];
    const END: Marks = &[(10, System), (11, Never)];
    for setting in FIELDS {
        let part = setting.part();
        let mut session = opened(setting, font_or_skip!(), |score| {
            for &(bar, kind) in SOURCE {
                setting.mark_all(score, bar, kind);
            }
            for held in &mut score.parts {
                held.staves[0].measures[2].staff_size = Some(9000);
            }
        });
        let copied = session.copy_bars(&range(part, 1, 3)).expect("drawn");
        let paste = |session: &mut Session, at: usize| {
            let chosen = range(part, at, at);
            let edit = session
                .paste_bars(&chosen, &copied)
                .expect("the metre fits");
            applied(session, edit.commands);
        };

        paste(&mut session, 5);
        assert_breaks(&session, setting, BARS, SOURCE);
        assert_eq!(held(&session, 6)[part].2, None);

        let mut other = marked(setting, font_or_skip!(), OTHER);
        paste(&mut other, 5);
        assert_breaks(&other, setting, BARS, OTHER);

        // Two of the three bars are new ones.
        let mut ending = marked(setting, font_or_skip!(), END);
        paste(&mut ending, BARS - 1);
        assert_breaks(&ending, setting, BARS + 2, END);
    }
}

#[test]
fn dividing_bars_anew_drops_never_and_carries_the_breaks() {
    use Break::{Never, Page, System};
    // Bars 1 to 6 counted from 0 become three bars of 8/4, so that two old
    // ones meet on a new one and the last goes to the bar after them.
    let cases: [(Marks, Marks); 4] = [
        (
            &[
                (1, Never),
                (2, Page),
                (3, Never),
                (4, System),
                (5, Never),
                (6, System),
                (7, Never),
            ],
            &[(2, Page), (3, System), (4, System)],
        ),
        (&[(2, Never), (3, Page), (6, Never)], &[(2, Page)]),
        (&[(6, Page), (7, System)], &[(4, Page)]),
        // The bar after is not divided, and keeps its own.
        (&[(7, Never)], &[(4, Never)]),
    ];
    let metre = BarChange::Time {
        beats: 8,
        unit: 4,
        symbol: None,
    };
    for setting in FIELDS {
        for (marks, left) in cases {
            let mut session = marked(setting, font_or_skip!(), marks);
            let chosen = range(setting.part(), 1, 6);
            let edit = session.change_bars(&chosen, metre).expect("it divides");
            applied(&mut session, edit.commands);
            assert_breaks(&session, setting, BARS - 3, left);
        }
    }
}

/// The breaks one staff holds: the score's, then its part's.
fn breaks_of(session: &Session, part: usize, staff: usize) -> [Vec<(usize, Break)>; 2] {
    let measures = &session.score().parts[part].staves[staff].measures;
    let read = |field: fn(&Measure) -> Option<Break>| {
        let bars = measures.iter().enumerate();
        bars.filter_map(|(at, bar)| Some((at, field(bar)?)))
            .collect()
    };
    [read(|bar| bar.system_break), read(|bar| bar.part_break)]
}

const SCORE_BREAKS: Marks = &[(7, Break::Page), (8, Break::Never), (9, Break::System)];
const FIRST_BREAKS: Marks = &[(1, Break::Page), (2, Break::Never)];
const SECOND_BREAKS: Marks = &[(4, Break::System), (5, Break::Never)];

/// Gives every staff the score's breaks and each of the two parts its own.
fn mark_parts(score: &mut Score) {
    for (part, own) in score.parts.iter_mut().zip([FIRST_BREAKS, SECOND_BREAKS]) {
        for staff in &mut part.staves {
            for &(bar, kind) in SCORE_BREAKS {
                staff.measures[bar].system_break = Some(kind);
            }
            for &(bar, kind) in own {
                staff.measures[bar].part_break = Some(kind);
            }
        }
    }
}

fn edit_parts(session: &mut Session, edit: PartEdit) {
    let before = json(session);
    let done = session.edit_parts(&edit, NameLanguage::English);
    done.expect("the edit is taken").expect("something changes");
    undoes(session, &before);
}

fn expected(score: Marks, own: Marks) -> [Vec<(usize, Break)>; 2] {
    [score.to_vec(), own.to_vec()]
}

#[test]
fn a_new_part_takes_the_scores_breaks_and_no_parts_own() {
    let mut session = opened(Setting::Unbroken, font_or_skip!(), |score| {
        mark_parts(score);
        score.parts[0].staves[0].measures[7].staff_size = Some(9000);
    });
    let add = PartEdit::Add {
        instrument: Instrument::Cello,
        below: None,
    };
    let held: Vec<Id> = session.score().parts.iter().map(|part| part.id).collect();
    edit_parts(&mut session, add);

    let parts = &session.score().parts;
    let added = parts.iter().position(|part| !held.contains(&part.id));
    let added = added.expect("a new part");
    assert_eq!(breaks_of(&session, added, 0), expected(SCORE_BREAKS, &[]));
    assert_eq!(parts[added].staves[0].measures[7].staff_size, Some(9000));
}

#[test]
fn a_staff_added_to_a_part_takes_that_parts_breaks() {
    let mut session = opened(Setting::Unbroken, font_or_skip!(), mark_parts);
    let part = session.score().parts[1].id;
    let instrument = Instrument::Piano;
    edit_parts(&mut session, PartEdit::Change { part, instrument });

    assert_eq!(session.score().parts[1].staves.len(), 2);
    assert_eq!(
        breaks_of(&session, 1, 1),
        expected(SCORE_BREAKS, SECOND_BREAKS)
    );
}

/// The second part on two staves, made a flute's one. The lower staff goes
/// to a part of its own where it has notes, and goes away where it rests.
fn made_one_staff(font: SmuflFont, lower_rests: bool) -> Session {
    let mut session = opened(Setting::Unbroken, font, |score| {
        let mut lower = measures(BARS);
        if lower_rests {
            for bar in &mut lower {
                bar.voices[0].events = vec![Event::Rest(Rest::new(Duration::Measure))];
            }
        }
        score.parts[1].staves.push(Staff::new(lower));
        score.assign_ids();
        mark_parts(score);
    });
    let part = session.score().parts[1].id;
    let instrument = Instrument::Flute;
    edit_parts(&mut session, PartEdit::Change { part, instrument });
    assert_eq!(session.score().parts[1].staves.len(), 1);
    session
}

#[test]
fn two_staves_made_one_keep_the_parts_breaks() {
    let session = made_one_staff(font_or_skip!(), true);
    assert_eq!(session.score().parts.len(), 2);
    assert_eq!(
        breaks_of(&session, 1, 0),
        expected(SCORE_BREAKS, SECOND_BREAKS)
    );
}

#[test]
fn a_staff_made_a_part_drops_the_breaks_of_the_part_it_left() {
    let session = made_one_staff(font_or_skip!(), false);
    assert_eq!(session.score().parts.len(), 3);
    assert_eq!(
        breaks_of(&session, 1, 0),
        expected(SCORE_BREAKS, SECOND_BREAKS)
    );
    assert_eq!(breaks_of(&session, 2, 0), expected(SCORE_BREAKS, &[]));
}

#[test]
fn a_part_that_comes_to_head_the_score_takes_no_other_parts_breaks() {
    for remove in [true, false] {
        let mut session = opened(Setting::Unbroken, font_or_skip!(), mark_parts);
        let [top, second] = [0, 1].map(|part| session.score().parts[part].id);
        let edit = match remove {
            true => PartEdit::Remove { part: top },
            false => PartEdit::Move {
                part: second,
                to: 0,
            },
        };
        edit_parts(&mut session, edit);
        assert_eq!(session.score().parts[0].id, second);
        assert_eq!(
            breaks_of(&session, 0, 0),
            expected(SCORE_BREAKS, SECOND_BREAKS)
        );
    }
}

/// Bars enough for four lines of an unbroken score: a line takes a dozen of
/// them, and a kept one up to sixteen.
const LONG: usize = 40;

/// Every part's bar `at` read through `held`, for the bars of `bars`.
fn assert_held(session: &Session, bars: std::ops::Range<usize>, expected: [Held; 2]) {
    for bar in bars {
        assert_eq!(held(session, bar), expected, "bar {bar}");
    }
}

/// Makes every bar of `bars` in both parts too wide to share a line with many.
fn crowd(score: &mut Score, bars: std::ops::Range<usize>) {
    for part in &mut score.parts {
        for measure in &mut part.staves[0].measures[bars.clone()] {
            measure.voices[0].events = (0..16)
                .map(|_| {
                    Event::Chord(Chord::single(
                        Pitch::new(Step::C, 0, 5),
                        Duration::new(NoteValue::Sixteenth),
                    ))
                })
                .collect();
        }
    }
    score.assign_ids();
}

/// Makes `change` once, and checks that one Undo takes it back, one Redo makes
/// it again and choosing it again changes nothing more.
fn once(session: &mut Session, chosen: BarRange, change: BarChange) {
    assert!(step(session, chosen, change), "{change:?}");
    assert!(!step(session, chosen, change), "{change:?} again");
}

/// Checks that `change` is refused for the bar numbered `number`, and leaves
/// the score, the revision, Undo and Redo as they were.
fn refused(session: &mut Session, chosen: BarRange, change: BarChange, number: u32) {
    // Something to undo and something to redo.
    let last = session.score().measure_count() - 1;
    let part = chosen.from.part;
    for bar in [last, last - 1] {
        let edit = session
            .change_bars(&range(part, bar, bar), BarChange::PageBreak)
            .expect("drawn");
        session.apply(edit.commands).expect("the batch applies");
    }
    session.undo().expect("a step to undo");
    let before = (json(session), session.revision(), lines(session));

    let answer = session.change_bars(&chosen, change);
    assert_eq!(answer, Err(BarRefusal::NoRoom { number }), "{change:?}");
    assert_eq!((json(session), session.revision(), lines(session)), before);
    assert!(session.can_undo());
    session.redo().expect("the step still to redo");
    assert!(!session.can_redo());
}

#[test]
fn previous_moves_bars_onto_the_system_before() {
    for setting in SETTINGS {
        let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
        let part = setting.part();
        let start = lines(&session);
        assert!(start.len() > 3, "{setting:?} {start:?}");

        let first = range(part, 0, 1);
        assert!(!marks(&session, first).takes_previous);
        assert!(!step(&mut session, first, BarChange::Previous));

        // From the third system, so that the one taking the bar has to be
        // given its own break.
        let (p, s) = (start[1], start[2]);
        let one = range(part, s, s);
        assert!(marks(&session, one).takes_previous);
        assert!(step(&mut session, one, BarChange::Previous));
        assert_eq!(held(&session, p), setting.written(Some(Break::System)));
        assert_held(&session, p + 1..s + 1, setting.written(Some(Break::Never)));
        assert_eq!(held(&session, s + 1), setting.written(Some(Break::System)));
        let now = lines(&session);
        assert_eq!(now[..2], start[..2], "{setting:?}");
        assert_eq!(now[2], s + 1, "{setting:?} {now:?}");
        if setting == Setting::Marked {
            let mut moved = start.clone();
            moved[2] = s + 1;
            assert_eq!(now, moved);
        }
    }
}

#[test]
fn previous_holds_a_system_that_fits_only_below_the_usual_floor() {
    let setting = Setting::Unbroken;
    let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
    let s = lines(&session)[1];
    // The break alone leaves the bars before it too many for one line.
    let control = opened_at(setting, LONG, font_or_skip!(), |score| {
        setting.mark_all(score, s + 1, Break::System);
    });
    let divided = lines(&control);
    assert!(divided[1] <= s, "{divided:?}");

    assert!(step(&mut session, range(0, s, s), BarChange::Previous));
    assert_eq!(lines(&session)[..2], [0, s + 1]);
}

#[test]
fn previous_goes_by_the_system_of_the_last_selected_bar() {
    let mut session = opened(Setting::Marked, font_or_skip!(), |_| {});
    // From the first system into the third: the third's bars up to the last
    // selected one join the second.
    assert!(step(&mut session, range(0, 2, 8), BarChange::Previous));
    assert_eq!(lines(&session), [0, 4, 9]);
}

#[test]
fn next_moves_bars_onto_the_system_after() {
    for setting in SETTINGS {
        let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
        let part = setting.part();
        let start = lines(&session);

        let (s, n) = (start[1], start[2]);
        for chosen in [range(part, s, s + 1), range(part, LONG - 1, LONG - 1)] {
            assert!(!marks(&session, chosen).takes_next, "{setting:?}");
            assert!(!step(&mut session, chosen, BarChange::Next));
        }

        // Several systems selected: the first bar's system is the one.
        let a = n - 2;
        let chosen = range(part, a, start[3]);
        assert!(marks(&session, chosen).takes_next);
        assert!(step(&mut session, chosen, BarChange::Next));
        assert_eq!(held(&session, a), setting.written(Some(Break::System)));
        let now = lines(&session);
        assert_eq!(now[..3], [0, s, a], "{setting:?} {now:?}");
        assert!(!now.contains(&n));
        if setting == Setting::Marked {
            // Written after the next system, so the two are held together.
            let after = start[3];
            assert_held(&session, a + 1..after, setting.written(Some(Break::Never)));
            assert_eq!(now[3], after);
        } else {
            // Nothing is written after, so the music flows on.
            assert_eq!(held(&session, n), setting.written(None));
            assert_held(&session, a + 1..LONG, setting.written(None));
        }
    }
}

#[test]
fn next_holds_bars_that_reach_the_end_of_the_score() {
    let mut session = opened(Setting::Marked, font_or_skip!(), |_| {});
    assert!(step(&mut session, range(0, 6, 6), BarChange::Next));
    assert_eq!(lines(&session), [0, 4, 6]);
    assert_held(
        &session,
        7..BARS,
        Setting::Marked.written(Some(Break::Never)),
    );
}

#[test]
fn next_leaves_bars_that_cannot_share_a_line_to_divide() {
    for setting in FIELDS {
        let mut session = opened_at(setting, LONG, font_or_skip!(), |score| {
            for bar in [12, 24, 36] {
                setting.mark_all(score, bar, Break::System);
            }
        });
        let part = setting.part();
        assert_eq!(lines(&session), [0, 12, 24, 36]);
        assert!(step(&mut session, range(part, 14, 14), BarChange::Next));
        assert_eq!(held(&session, 14), setting.written(Some(Break::System)));
        assert_held(&session, 15..36, setting.written(None));
        let now = lines(&session);
        assert_eq!(now[..3], [0, 12, 14], "{now:?}");
        assert_eq!(*now.last().expect("systems"), 36);
        assert!(now.len() > 4, "{now:?}");
    }
}

#[test]
fn a_page_break_moves_with_its_staff_size() {
    for setting in SETTINGS {
        let prepare = |score: &mut Score| {
            setting.mark_all(score, 4, Break::Page);
            setting.mark_all(score, 8, Break::System);
            for part in &mut score.parts {
                part.staves[0].measures[4].staff_size = Some(9000);
            }
        };
        // Sizes are read by the score view alone, and the part view leaves
        // them where they are.
        let part_view = setting == Setting::Part;
        let part = setting.part();
        let expected = |kind: Option<Break>, size: Option<u16>| {
            let mut held = setting.written(kind);
            for (_, _, staff_size) in &mut held {
                *staff_size = size;
            }
            held
        };
        let (stays, moved) = if part_view {
            (Some(9000), None)
        } else {
            (None, Some(9000))
        };

        let mut session = opened(setting, font_or_skip!(), prepare);
        assert!(step(&mut session, range(part, 4, 4), BarChange::Previous));
        assert_eq!(held(&session, 4), expected(Some(Break::Never), stays));
        assert_eq!(held(&session, 5), expected(Some(Break::Page), moved));
        assert!(opens_page(&session, 5), "{setting:?}");
        assert!(!opens_system(&session, 4));

        let mut session = opened(setting, font_or_skip!(), prepare);
        assert!(step(&mut session, range(part, 2, 2), BarChange::Next));
        assert_eq!(held(&session, 2), expected(Some(Break::Page), moved));
        assert_eq!(held(&session, 4), expected(Some(Break::Never), stays));
        assert!(opens_page(&session, 2), "{setting:?}");
        assert!(!opens_system(&session, 4));
    }
}

#[test]
fn a_bar_that_starts_a_page_keeps_it() {
    for setting in FIELDS {
        let mut session = opened(setting, font_or_skip!(), |score| {
            setting.mark_all(score, 2, Break::Page);
            setting.mark_all(score, 6, Break::System);
            setting.mark_all(score, 8, Break::Page);
        });
        let part = setting.part();
        // The whole third system: the bar after it starts a page already.
        assert!(step(&mut session, range(part, 6, 7), BarChange::Previous));
        assert_eq!(held(&session, 2), setting.written(Some(Break::Page)));
        assert_eq!(held(&session, 6), setting.written(Some(Break::Never)));
        assert_eq!(held(&session, 8), setting.written(Some(Break::Page)));
        assert_eq!(lines(&session), [0, 2, 8]);
    }
}

#[test]
fn one_system_is_put_on_and_taken_off() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let part = setting.part();
        let before = lines(&session);
        let chosen = range(part, 2, 9);
        assert!(!marks(&session, chosen).one_system);

        assert!(step(&mut session, chosen, BarChange::OneSystem));
        assert!(marks(&session, chosen).one_system, "{setting:?}");
        assert_eq!(lines(&session), [0, 2, 10], "{setting:?}");
        assert_eq!(held(&session, 2), setting.written(Some(Break::System)));
        assert_held(&session, 3..10, setting.written(Some(Break::Never)));
        assert_eq!(held(&session, 10), setting.written(Some(Break::System)));
        // Only just what the selection holds.
        assert!(!marks(&session, range(part, 2, 8)).one_system);

        assert!(step(&mut session, chosen, BarChange::OneSystem));
        assert!(!marks(&session, chosen).one_system);
        assert_held(&session, 2..11, setting.written(None));
        if setting != Setting::Marked {
            assert_eq!(lines(&session), before);
        }
    }
}

#[test]
fn one_system_at_the_ends_of_the_score_writes_no_break_there() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let part = setting.part();
        for (first, last, expected) in [(0, 2, 3), (9, 11, 9)] {
            let chosen = range(part, first, last);
            assert!(step(&mut session, chosen, BarChange::OneSystem));
            assert!(marks(&session, chosen).one_system, "{setting:?}");
            assert!(opens_system(&session, expected));
        }
        let none = setting.written(None);
        assert_eq!(held(&session, 0), none);
        assert_eq!(
            held(&session, BARS - 1),
            setting.written(Some(Break::Never))
        );
    }
}

#[test]
fn one_system_keeps_the_page_breaks_around_it_and_drops_those_inside() {
    let setting = Setting::Unbroken;
    let mut session = opened(setting, font_or_skip!(), |score| {
        for bar in [2, 5, 8] {
            setting.mark_all(score, bar, Break::Page);
            for part in &mut score.parts {
                part.staves[0].measures[bar].staff_size = Some(9000);
            }
        }
    });
    let chosen = range(0, 2, 7);
    assert!(step(&mut session, chosen, BarChange::OneSystem));
    let page = [(Some(Break::Page), None, Some(9000)); 2];
    assert_eq!(held(&session, 2), page);
    assert_eq!(held(&session, 5), setting.written(Some(Break::Never)));
    assert_eq!(held(&session, 8), page);
    assert!(opens_page(&session, 2) && opens_page(&session, 8));
    assert!(!opens_system(&session, 5));

    // Taken off, they stay.
    assert!(step(&mut session, chosen, BarChange::OneSystem));
    assert_eq!(held(&session, 2), page);
    assert_held(&session, 3..8, setting.written(None));
    assert_eq!(held(&session, 8), page);
    assert!(!marks(&session, chosen).one_system);
}

#[test]
fn taking_one_system_off_leaves_the_kept_ones_beside_it() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let part = setting.part();
        once(&mut session, range(part, 0, 0), BarChange::PerSystem(3));
        let kept = [range(part, 0, 2), range(part, 6, 8)];
        assert!(step(&mut session, range(part, 3, 5), BarChange::OneSystem));
        assert_eq!(lines(&session), [0, 3, 6, 9], "{setting:?}");
        assert_held(&session, 4..6, setting.written(None));
        for beside in kept {
            assert!(marks(&session, beside).one_system, "{setting:?}");
        }
        // At the end of the held ones only the outer break goes.
        assert!(step(&mut session, kept[1], BarChange::OneSystem));
        assert_eq!(held(&session, 6), setting.written(None));
        assert_eq!(
            held(&session, 9),
            setting.written(Some(Break::System)),
            "the last three are still held"
        );
    }
}

#[test]
fn bars_per_system_reach_the_end_from_one_bar_and_only_the_selected_from_more() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let part = setting.part();
        let one = range(part, 2, 2);
        assert!(!step(&mut session, one, BarChange::PerSystem(0)));

        once(&mut session, one, BarChange::PerSystem(3));
        assert_eq!(lines(&session), [0, 2, 5, 8, 11], "{setting:?}");
        assert_eq!(held(&session, 2), setting.written(Some(Break::System)));
        assert_held(&session, 3..5, setting.written(Some(Break::Never)));
        session.undo().expect("the step just made");

        once(&mut session, range(part, 2, 6), BarChange::PerSystem(2));
        assert_held(&session, 7..8, setting.written(Some(Break::System)));
        let expected: &[usize] = if setting == Setting::Marked {
            &[0, 2, 4, 6, 7, 8]
        } else {
            &[0, 2, 4, 6, 7]
        };
        assert_eq!(lines(&session), expected, "{setting:?}");
    }
}

/// The second part rests from its fifth bar to its ninth, which its own view
/// draws as one bar.
fn resting(font: SmuflFont) -> Session {
    opened(Setting::Part, font, |score| {
        for measure in &mut score.parts[1].staves[0].measures[4..9] {
            let event = &mut measure.voices[0].events[0];
            let mut rest = Rest::new(Duration::Measure);
            rest.id = event.id();
            *event = Event::Rest(rest);
        }
    })
}

#[test]
fn a_gathered_rest_is_one_bar_of_a_system() {
    let setting = Setting::Part;
    let mut session = resting(font_or_skip!());
    once(&mut session, range(1, 0, 0), BarChange::PerSystem(2));
    assert_eq!(lines(&session), [0, 2, 4, 10]);
    // Every bar of the rest, so that it stays on the line once it breaks up.
    assert_held(&session, 5..10, setting.written(Some(Break::Never)));
    assert!(marks(&session, range(1, 4, 9)).one_system);

    // The rest alone stands for every bar from it on.
    let mut session = resting(font_or_skip!());
    once(&mut session, range(1, 6, 6), BarChange::PerSystem(1));
    assert_eq!(lines(&session), [0, 4, 9, 10, 11]);
}

#[test]
fn bars_that_do_not_fit_one_system_are_refused() {
    for setting in SETTINGS {
        let part = setting.part();
        // Twelve bars to a line, so that two lines cannot become one.
        let lines_of_twelve = |score: &mut Score| {
            for bar in [12, 24, 36] {
                setting.mark_all(score, bar, Break::System);
            }
        };
        if setting != Setting::Marked {
            let mut session = opened_at(setting, LONG, font_or_skip!(), lines_of_twelve);
            refused(&mut session, range(part, 23, 23), BarChange::Previous, 1);
            refused(&mut session, range(part, 24, 35), BarChange::Previous, 13);
        }
        let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
        refused(&mut session, range(part, 2, 25), BarChange::OneSystem, 3);
        refused(&mut session, range(part, 0, 0), BarChange::PerSystem(20), 1);

        // Named is the first group that does not fit.
        let mut session = opened_at(setting, LONG, font_or_skip!(), |score| crowd(score, 16..24));
        refused(&mut session, range(part, 0, 0), BarChange::PerSystem(8), 17);
    }
}

#[test]
fn a_session_without_pages_has_no_systems_to_move_between() {
    let mut score = piece();
    Setting::Unbroken.mark_all(&mut score, 4, Break::System);
    let mut options = EngraveOptions::default();
    options.rests.consolidate = false;
    options.system.hide_empty = HideEmptyStaves::Never;
    let mut session = Session::open_undrawn(
        Document::new(score, options),
        font_or_skip!(),
        Box::new(NominalText),
    );
    let chosen = range(0, 5, 6);
    assert!(!marks(&session, chosen).takes_previous);
    assert!(!marks(&session, chosen).takes_next);
    assert!(!step(&mut session, chosen, BarChange::Previous));
    assert!(!step(&mut session, chosen, BarChange::Next));
    assert!(session.breaks_on(0).is_empty());

    assert!(step(&mut session, chosen, BarChange::OneSystem));
    assert!(marks(&session, chosen).one_system);
    assert!(step(&mut session, chosen, BarChange::OneSystem));
    once(&mut session, range(0, 8, 8), BarChange::PerSystem(2));
    assert_eq!(
        held(&session, 10),
        Setting::Unbroken.written(Some(Break::System))
    );
}

/// The kinds of the signs of every page, with the first bar of the system each
/// stands at, and the checks that each stands at its system's top right.
fn signs(session: &Session) -> Vec<(usize, BreakKind)> {
    let mut found = Vec::new();
    for (page, held) in session.layout().pages.iter().enumerate() {
        let drawn = session.draw(page).cloned();
        let signs = session.breaks_on(page);
        assert_eq!(session.draw(page).cloned(), drawn);
        for sign in signs {
            let system = held
                .systems
                .iter()
                .find(|system| system.staves[0].top == sign.at.y)
                .expect("a sign at a system of the page");
            let end = system.staves[0]
                .marks
                .iter()
                .find_map(|mark| match &mark.kind {
                    MarkKind::Line(line) if line.role == MarkRole::StaffLine => Some(line.to.x),
                    _ => None,
                });
            assert_eq!(Some(sign.at.x), end);
            found.push((first_bar(system), sign.kind));
        }
    }
    found
}

#[test]
fn a_sign_stands_at_the_end_of_a_broken_or_kept_system() {
    use BreakKind::{Kept, Page, System};
    for setting in FIELDS {
        let mut session = opened(setting, font_or_skip!(), |score| {
            setting.mark_all(score, 4, Break::System);
            setting.mark_all(score, 5, Break::Never);
            setting.mark_all(score, 6, Break::Never);
            setting.mark_all(score, 7, Break::Never);
            setting.mark_all(score, 8, Break::Page);
            // A key announced past the last barline of the first system.
            for part in &mut score.parts {
                part.staves[0].measures[4].attributes.key = Some(Key::Fifths(3));
            }
        });
        assert_eq!(
            signs(&session),
            [(0, System), (4, Page), (4, Kept)],
            "{setting:?}"
        );
        let page = &session.layout().pages[0];
        assert!(session.breaks_on(0)[0].at.x > page.systems[0].right);
        assert!(session.breaks_on(9).is_empty());

        // The other view has none of them.
        let other = match setting {
            Setting::Part => View::Score,
            _ => View::Part(session.score().parts[1].id),
        };
        session.set_view(other).expect("a view of the score");
        assert_eq!(signs(&session), [], "{setting:?}");
    }
}

#[test]
fn a_change_of_staff_size_is_a_page_sign_in_the_score_alone() {
    let mut session = opened(Setting::Unbroken, font_or_skip!(), |score| {
        score.parts[1].staves[0].measures[7].staff_size = Some(9000);
    });
    assert_eq!(signs(&session), [(0, BreakKind::Page)]);
    let id = session.score().parts[1].id;
    session.set_view(View::Part(id)).expect("a part");
    assert_eq!(signs(&session), []);
}

#[test]
fn all_bars_cover_every_staff_of_the_view() {
    for setting in SETTINGS {
        let mut session = opened(setting, font_or_skip!(), |_| {});
        let all = session.all_bars().expect("bars");
        let first = setting.part();
        assert_eq!(all.from, range(first, 0, 0).from);
        assert_eq!(all.to, range(1, BARS - 1, BARS - 1).from);
        assert!(all.stack);
        assert_eq!(
            session.bars_spanned(&all).map(|all| all.to.measure),
            Some(BARS - 1)
        );

        if setting == Setting::Marked {
            assert!(step(&mut session, all, BarChange::ClearBreaks));
            let unbroken = opened(Setting::Unbroken, font_or_skip!(), |_| {});
            assert_eq!(lines(&session), lines(&unbroken));
        }
    }
    let empty = Session::open(
        Document::new(Score::default(), EngraveOptions::default()),
        font_or_skip!(),
        Box::new(NominalText),
    );
    assert_eq!(empty.all_bars(), None);
}

#[test]
fn the_sources_page_count_goes_with_the_last_page_break() {
    let setting = Setting::Unbroken;
    let mut session = opened(setting, font_or_skip!(), |score| {
        for bar in [3, 6] {
            setting.mark_all(score, bar, Break::Page);
        }
    });
    let mut options = session.options().clone();
    options.page.source_pages = Some(3);
    session.set_options(options).expect("another setting");
    let pages = |session: &Session| session.options().page.source_pages;

    // One of two taken off leaves the count, which Undo then need not restore.
    assert!(step(&mut session, range(0, 3, 3), BarChange::PageBreak));
    assert_eq!(pages(&session), Some(3));
    assert!(step(&mut session, range(0, 0, 11), BarChange::ClearBreaks));
    assert_eq!(pages(&session), None);
    session.undo().expect("the step just made");
    assert_eq!(pages(&session), Some(3));
    session.redo().expect("the step just undone");
    assert_eq!(pages(&session), None);
    // A page break of the user's own does not bring it back.
    assert!(step(&mut session, range(0, 5, 5), BarChange::PageBreak));
    assert_eq!(pages(&session), None);
}

#[test]
fn a_held_system_that_no_longer_fits_is_refused_and_not_passed_over() {
    let setting = Setting::Unbroken;
    let mut session = opened(setting, font_or_skip!(), |_| {});
    let one = range(0, 0, 0);
    once(&mut session, one, BarChange::PerSystem(6));
    assert_eq!(lines(&session), [0, 6]);
    assert!(!step(&mut session, one, BarChange::PerSystem(6)));

    let mut options = session.options().clone();
    options.staff.space_mm *= 4.0;
    session.set_options(options).expect("another setting");
    assert!(lines(&session).len() > 2, "premise: the systems divide");
    assert_eq!(
        session.change_bars(&one, BarChange::PerSystem(6)),
        Err(BarRefusal::NoRoom { number: 1 })
    );
}

#[test]
fn bars_moved_on_that_do_not_fit_leave_nothing_held() {
    let setting = Setting::Unbroken;
    let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
    assert!(step(&mut session, range(0, 12, 23), BarChange::OneSystem));
    assert!(step(&mut session, range(0, 24, 35), BarChange::OneSystem));
    assert!(step(&mut session, range(0, 14, 14), BarChange::Next));
    assert_eq!(held(&session, 14), setting.written(Some(Break::System)));
    assert_held(&session, 15..36, setting.written(None));
    // A break put in later holds nothing together either.
    assert!(step(&mut session, range(0, 24, 24), BarChange::SystemBreak));
    assert!(!signs(&session).contains(&(24, BreakKind::Kept)));
}

#[test]
fn a_held_stretch_that_had_to_divide_has_no_padlock() {
    let setting = Setting::Unbroken;
    let session = opened_at(setting, LONG, font_or_skip!(), |score| {
        setting.mark_all(score, 1, Break::System);
        for bar in 2..38 {
            setting.mark_all(score, bar, Break::Never);
        }
        setting.mark_all(score, 38, Break::System);
    });
    assert!(lines(&session).len() > 3, "premise: it divides");
    let kinds = signs(&session);
    assert!(kinds.iter().all(|&(_, kind)| kind != BreakKind::Kept));
}

#[test]
fn a_moved_page_break_takes_its_size_and_leaves_none_behind() {
    let setting = Setting::Unbroken;
    let sized = |score: &mut Score, bar: usize, size: u16| {
        for part in &mut score.parts {
            part.staves[0].measures[bar].staff_size = Some(size);
        }
    };
    // Bars moved on, where the joined ones do not fit and divide.
    let mut session = opened_at(setting, LONG, font_or_skip!(), |score| {
        setting.mark_all(score, 12, Break::System);
        setting.mark_all(score, 36, Break::System);
        sized(score, 24, 9000);
    });
    assert!(step(&mut session, range(0, 14, 14), BarChange::Next));
    assert_eq!(held(&session, 14).map(|(.., size)| size), [Some(9000); 2]);
    assert_eq!(held(&session, 24), setting.written(None));

    // Bars moved back up to a bar that has a size of its own, which it keeps.
    let mut session = opened(setting, font_or_skip!(), |score| {
        sized(score, 4, 9000);
        sized(score, 8, 8000);
    });
    assert!(step(&mut session, range(0, 7, 7), BarChange::Previous));
    assert_eq!(held(&session, 8).map(|(.., size)| size), [Some(8000); 2]);
}

#[test]
fn a_single_bar_beside_a_kept_system_does_not_keep_its_break() {
    let setting = Setting::Unbroken;
    let mut session = opened(setting, font_or_skip!(), |score| {
        setting.mark_all(score, 5, Break::System);
    });
    let chosen = range(0, 6, 8);
    assert!(step(&mut session, chosen, BarChange::OneSystem));
    assert!(step(&mut session, chosen, BarChange::OneSystem));
    assert_eq!(held(&session, 5), setting.written(Some(Break::System)));
    assert_held(&session, 6..10, setting.written(None));
}

/// Checks that `session` shows what its document opens to.
fn assert_as_opened(session: &Session, font: SmuflFont) {
    let mut fresh = Session::open(session.document(), font, Box::new(NominalText));
    fresh.set_view(session.view()).expect("the part is there");
    assert_eq!(session.layout(), fresh.layout());
}

#[test]
fn a_change_tried_out_draws_what_the_score_opens_to() {
    for setting in SETTINGS {
        let mut session = opened_at(setting, LONG, font_or_skip!(), |_| {});
        let part = setting.part();
        let bar = lines(&session)[2];
        let chosen = range(part, bar, bar);
        let plan = |session: &Session| {
            let edit = session.change_bars(&chosen, BarChange::Previous);
            let commands = edit.expect("the bar fits the system before").commands;
            assert!(!commands.is_empty(), "{setting:?}");
            commands
        };

        let commands = plan(&session);
        session.apply(commands).expect("the batch applies");
        assert_as_opened(&session, font_or_skip!());
        session.undo().expect("a step to undo");

        // The pages tried out are not those of another batch.
        plan(&session);
        let double = BarChange::Barline(Barline::Double);
        let other = session.change_bars(&chosen, double).expect("drawn");
        session.apply(other.commands).expect("the batch applies");
        assert_as_opened(&session, font_or_skip!());

        // Nor of the same one after the score has changed.
        let commands = plan(&session);
        session.undo().expect("a step to undo");
        session.apply(commands).expect("the batch applies");
        assert_as_opened(&session, font_or_skip!());
    }
}
