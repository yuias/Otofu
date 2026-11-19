//! A run that names a family is set in it first, with the usual stack behind.

use otofu_drawlist::{FontId, FontKind, FontSpec, FontStyle, Ink, Point, Text, TextAlign};
use otofu_font::{FontLibrary, NominalText, TextFont, TextMetrics};

const SERIF: [&str; 4] = [
    "SourceSerif4-Regular.otf",
    "SourceSerif4-Bold.otf",
    "SourceSerif4-It.otf",
    "SourceSerif4-BoldIt.otf",
];
const HAN: &str = "SourceHanSerifJP-Regular.otf";
const GROTESK: [&str; 2] = ["OverusedGrotesk-Roman.otf", "OverusedGrotesk-Italic.otf"];

struct Setup {
    library: FontLibrary,
    /// The Grotesk family as the loaded face records it.
    grotesk: String,
    /// Where the Source Han face sits in `text()`.
    han: usize,
}

/// Source Serif first, then Source Han, then Grotesk: the order a document
/// stack followed by a lyric family appended after it would have.
fn setup() -> Option<Setup> {
    let dir = otofu_font::assets_dir()?;
    let mut library = FontLibrary::new();
    let mut grotesk = None;
    let mut han = None;
    for name in SERIF.iter().chain([&HAN]).chain(GROTESK.iter()) {
        let Ok(font) = TextFont::load(&dir.join(name)) else {
            eprintln!("skipping: {name} not found; run scripts/fetch-assets.sh");
            return None;
        };
        if *name == GROTESK[0] {
            grotesk = Some(font.family().to_owned());
        }
        if *name == HAN {
            han = Some(library.text().len());
        }
        library.insert_text(font);
    }
    Some(Setup {
        library,
        grotesk: grotesk?,
        han: han?,
    })
}

fn grotesk_indexes(setup: &Setup) -> Vec<usize> {
    setup
        .library
        .text()
        .iter()
        .enumerate()
        .filter(|(_, font)| font.family() == setup.grotesk)
        .map(|(index, _)| index)
        .collect()
}

#[test]
fn a_named_family_measures_in_its_own_face() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    let grotesk = grotesk_indexes(&setup);
    let regular = library
        .text()
        .iter()
        .find(|font| font.family() == setup.grotesk && !font.is_italic())
        .expect("the Grotesk upright is loaded");

    let named = library.width_in(Some(&setup.grotesk), "Ave Maria", false, false);
    let stack = library.width("Ave Maria", false, false);
    assert_ne!(named, stack);

    let ems: f32 = regular
        .shape("Ave Maria")
        .iter()
        .map(|glyph| glyph.advance)
        .sum();
    assert_eq!(named, ems / regular.cap_height());
    assert!(!grotesk.is_empty());
}

#[test]
fn no_family_or_an_unknown_one_measures_as_before() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    // The generic name is what a draw list says when it names nothing.
    for text in ["Ave Maria", "Ave あ", "fi AV"] {
        let plain = library.width(text, false, false);
        for family in [None, Some("No Such Family"), Some("serif")] {
            assert_eq!(
                library.width_in(family, text, false, false).to_bits(),
                plain.to_bits(),
                "{text:?} in {family:?}"
            );
            let before = library.plan(text, false, false);
            let after = library.plan_in(family, text, false, false);
            assert_eq!(before.len(), after.len());
            for (before, after) in before.iter().zip(&after) {
                assert_eq!(before.font, after.font);
                assert_eq!(before.source, after.source);
                assert_eq!(before.glyphs, after.glyphs);
            }
        }
    }
    assert_eq!(
        library.descent_in(Some("No Such Family")).to_bits(),
        library.descent().to_bits()
    );
}

#[test]
fn kana_behind_a_named_family_falls_back_to_the_stack() {
    let Some(setup) = setup() else {
        return;
    };
    let runs = setup
        .library
        .plan_in(Some(&setup.grotesk), "Ave あ", false, false);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].source, "Ave ");
    assert!(grotesk_indexes(&setup).contains(&runs[0].font));
    assert_eq!(runs[1].source, "あ");
    assert_eq!(runs[1].font, setup.han);
}

#[test]
fn a_named_family_sets_the_size_by_its_own_cap_height() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    let regular = library
        .text()
        .iter()
        .find(|font| font.family() == setup.grotesk && !font.is_italic())
        .expect("the Grotesk upright is loaded");
    assert_eq!(
        library.cap_height_in(Some(&setup.grotesk)),
        Some(regular.cap_height())
    );
    assert_eq!(
        library.cap_height_in(None),
        Some(library.text()[0].cap_height())
    );
    assert_eq!(
        library.cap_height_in(Some("No Such Family")),
        Some(library.text()[0].cap_height())
    );
    assert_eq!(FontLibrary::new().cap_height_in(None), None);
}

#[test]
fn has_family_ignores_ascii_case() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    assert!(library.has_family(&setup.grotesk));
    assert!(library.has_family(&setup.grotesk.to_uppercase()));
    assert!(!library.has_family("No Such Family"));
}

#[test]
fn nominal_text_answers_with_its_own_width() {
    assert_eq!(
        NominalText.width_in(Some("x"), "Ave Maria", false, false),
        NominalText.width("Ave Maria", false, false)
    );
    assert_eq!(NominalText.descent_in(Some("x")), NominalText.descent());
    assert!(!NominalText.has_family("x"));
}

#[test]
fn ink_descent_follows_the_glyphs_actually_set() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    let flat = library.ink_descent_in(None, "we", false, false);
    let hanging = library.ink_descent_in(None, "gp", false, false);
    assert!(flat < 0.05, "'we' has no ink below the baseline: {flat}");
    assert!(
        hanging > 0.2 && hanging < library.descent_in(None) + 0.5,
        "'gp' hangs below the baseline: {hanging}"
    );
    assert_eq!(library.ink_descent_in(None, "", false, false), 0.0);
    assert!(library.ink_descent_in(None, "-", false, false) < 0.05);
}

#[test]
fn nominal_text_has_no_ink_of_its_own() {
    assert_eq!(
        NominalText.ink_descent_in(None, "we", false, false),
        NominalText.descent()
    );
}

fn text(content: &str, align: TextAlign) -> Text {
    Text {
        ink: Ink::Black,
        font: FontId(0),
        content: content.to_owned(),
        origin: Point { x: 50.0, y: 10.0 },
        size: 1.5,
        align,
    }
}

fn spec(family: &str) -> FontSpec {
    FontSpec {
        kind: FontKind::Text,
        family: family.to_owned(),
        style: FontStyle::REGULAR,
    }
}

#[test]
fn places_a_centred_run_about_its_origin() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    let spec = spec("serif");
    let first_x = |align| {
        let placed = library.place_text(&text("Ave Maria", align), &spec);
        assert!(!placed.is_empty());
        for glyph in &placed {
            assert_eq!(glyph.origin.y, 10.0);
        }
        placed[0].origin.x
    };
    // `width_in` counts cap heights, which is what `Text::size` is in.
    let width = library.width("Ave Maria", false, false) * 1.5;

    assert!((first_x(TextAlign::Start) - 50.0).abs() < 1e-4);
    assert!((first_x(TextAlign::Center) - (50.0 - width / 2.0)).abs() < 1e-3);
    assert!((first_x(TextAlign::End) - (50.0 - width)).abs() < 1e-3);

    let placed = library.place_text(&text("Ave Maria", TextAlign::Start), &spec);
    assert!(
        placed
            .windows(2)
            .all(|pair| pair[0].origin.x < pair[1].origin.x)
    );
}

#[test]
fn sizes_a_mixed_script_run_by_the_first_face() {
    let Some(setup) = setup() else {
        return;
    };
    let library = &setup.library;
    let run = text("Ave あ", TextAlign::Start);

    let placed = library.place_text(&run, &spec("serif"));
    assert!(placed.iter().any(|glyph| glyph.font == setup.han));
    let by_first = 1.5 / library.text()[0].cap_height();
    assert!(placed.iter().all(|glyph| glyph.size == by_first));

    // A family the library holds is the first face of its own order.
    let named = library.place_text(&run, &spec(&setup.grotesk));
    let by_grotesk = 1.5 / library.cap_height_in(Some(&setup.grotesk)).unwrap();
    assert!(named.iter().all(|glyph| glyph.size == by_grotesk));
    assert_ne!(by_first, by_grotesk);

    assert!(
        FontLibrary::new()
            .place_text(&run, &spec("serif"))
            .is_empty()
    );
}
