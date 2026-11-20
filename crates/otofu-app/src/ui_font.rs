//! The UI font: found among the installed fonts at run time, since none is
//! bundled. A font is chosen once, here, and `style::install` only registers
//! what this resolves, so a test can hand it a fixed font.

use std::sync::LazyLock;

use eframe::egui::{FontData, epaint::text::VariationCoords};
use fontdb::{Database, FaceInfo, Source, Stretch, Style};

/// The weights the UI draws text in: regular, medium and semibold.
pub const WEIGHTS: [u16; 3] = [400, 500, 600];

/// The faces that follow the chosen font, one list of alternatives per place
/// in the chain: the first alternative that is installed is used. They are the
/// operating system's own UI font, then its Japanese one, so that a chosen
/// font that lacks Japanese still shows it.
#[cfg(target_os = "macos")]
const SYSTEM: [&[&str]; 2] = [
    &[".SF NS", "Helvetica Neue"],
    &["Hiragino Sans", "Hiragino Kaku Gothic ProN"],
];
#[cfg(windows)]
const SYSTEM: [&[&str]; 2] = [
    &["Segoe UI"],
    &["Yu Gothic UI", "Meiryo UI", "Meiryo", "MS UI Gothic"],
];
#[cfg(not(any(target_os = "macos", windows)))]
const SYSTEM: [&[&str]; 2] = [
    &["Cantarell", "Noto Sans", "Ubuntu", "DejaVu Sans"],
    &[
        "Noto Sans CJK JP",
        "Noto Sans JP",
        "IPAexGothic",
        "IPAGothic",
        "TakaoPGothic",
        "VL PGothic",
    ],
];

/// The key symbols of the shortcuts (⌘ ⌫ ⌦), which neither egui's fonts nor
/// most UI fonts draw. The web gets them from the browser's fallback fonts.
#[cfg(target_os = "macos")]
const SYMBOLS: &[&str] = &["Apple Symbols"];
#[cfg(windows)]
const SYMBOLS: &[&str] = &["Segoe UI Symbol"];
#[cfg(not(any(target_os = "macos", windows)))]
const SYMBOLS: &[&str] = &["Noto Sans Symbols 2", "DejaVu Sans"];

/// The faces the UI is drawn in, in fallback order for each weight in
/// `WEIGHTS`.
#[derive(Clone, Default)]
pub struct UiFont {
    /// Tried before egui's own fonts.
    pub weights: [Vec<FontData>; 3],
    /// Tried after them, for what they lack.
    pub symbols: Vec<FontData>,
}

impl UiFont {
    /// `bytes` at every weight, with no system fonts.
    pub fn fixed(bytes: Vec<u8>) -> Self {
        let face = FontData::from_owned(bytes);
        Self {
            weights: std::array::from_fn(|_| vec![face.clone()]),
            symbols: Vec::new(),
        }
    }

    /// The font for `family`, or the system's where it is `None` or not
    /// installed.
    pub fn resolve(family: Option<&str>) -> Self {
        Self::resolve_in(&INSTALLED, family)
    }

    /// The families that can be chosen, sorted.
    pub fn installed_families() -> &'static [String] {
        &FAMILIES
    }

    fn resolve_in(db: &Database, family: Option<&str>) -> Self {
        let chosen = family
            .filter(|name| nearest(db, &[name], 400).is_some())
            .map(|name| [name]);
        let mut weights = WEIGHTS.map(|weight| {
            chosen
                .iter()
                .map(|name| name.as_slice())
                .chain(SYSTEM)
                .filter_map(|names| nearest(db, names, weight))
                .collect::<Vec<_>>()
        });
        let mut symbols: Vec<FontData> = nearest(db, SYMBOLS, 400).into_iter().collect();
        for faces in &mut weights {
            align_baselines(faces);
        }
        // The symbols follow egui's own fonts, but the baseline is the lead's.
        if let Some(lead) = weights[0].first() {
            let mut chain = vec![lead.clone()];
            chain.append(&mut symbols);
            align_baselines(&mut chain);
            symbols = chain.split_off(1);
        }
        Self { weights, symbols }
    }
}

/// A face's ascent, descent (negative) and line gap, in em.
type LineMetrics = (f32, f32, f32);

fn line_metrics(font: &FontData) -> Option<LineMetrics> {
    let face = ttf_parser::Face::parse(font.bytes(), font.index).ok()?;
    let em = f32::from(face.units_per_em());
    Some((
        f32::from(face.ascender()) / em,
        f32::from(face.descender()) / em,
        f32::from(face.line_gap()) / em,
    ))
}

/// Moves each face after the first down so that its baseline is the first's.
/// egui puts the middle of a fallback face's line on the middle of the lead's
/// line, which puts the baselines apart where the two split their line
/// differently between ascent and descent (Hiragino Sans against SF).
fn align_baselines(faces: &mut [FontData]) {
    let Some((lead, rest)) = faces.split_first_mut() else {
        return;
    };
    let Some(lead) = line_metrics(lead) else {
        return;
    };
    let height = |(ascent, descent, gap): LineMetrics| ascent - descent + gap;
    for face in rest {
        if let Some(metrics) = line_metrics(face) {
            face.tweak.y_offset_factor =
                lead.0 - metrics.0 - 0.5 * (height(lead) - height(metrics));
        }
    }
}

/// Every installed font, read once: a scan of the system's font folders.
static INSTALLED: LazyLock<Database> = LazyLock::new(|| {
    let mut db = Database::new();
    db.load_system_fonts();
    db
});

static FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| families_in(&INSTALLED));

fn families_in(db: &Database) -> Vec<String> {
    let mut names: Vec<String> = db
        .faces()
        // A name that starts with a dot is the system's own, not offered for
        // choosing (macOS's UI font is one).
        .filter(|face| face.families.iter().all(|(name, _)| !name.starts_with('.')))
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names
}

fn is_named(face: &FaceInfo, names: &[&str]) -> bool {
    face.families
        .iter()
        .any(|(family, _)| names.iter().any(|name| family.eq_ignore_ascii_case(name)))
}

/// The upright face of the first of `names` that is installed, at the weight
/// nearest `weight`. A variable font is set to `weight` itself. Nothing is
/// synthesised: a family without that weight is drawn at the one it has.
fn nearest(db: &Database, names: &[&str], weight: u16) -> Option<FontData> {
    names.iter().find_map(|name| {
        let face = db
            .faces()
            .filter(|face| {
                is_named(face, &[*name])
                    && face.style == Style::Normal
                    && face.stretch == Stretch::Normal
            })
            // A tie goes to the lighter face, as in CSS, except above medium,
            // where it goes to the heavier.
            .min_by_key(|face| {
                let gap = face.weight.0.abs_diff(weight);
                (
                    gap,
                    if weight > 500 {
                        u16::MAX - face.weight.0
                    } else {
                        face.weight.0
                    },
                )
            })?;
        let data = match &face.source {
            Source::Binary(data) | Source::SharedFile(_, data) => data.clone(),
            Source::File(path) => std::sync::Arc::new(std::fs::read(path).ok()?),
        };
        let mut font = FontData::from_blob(data, face.index);
        if let Some(axis) = font
            .variation_axes()
            .iter()
            .find(|axis| axis.tag.to_be_bytes() == *b"wght")
        {
            font.tweak.coords = VariationCoords::new([(
                b"wght",
                f32::from(weight).clamp(axis.range.min, axis.range.max),
            )]);
        }
        Some(font)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database of the fetched assets alone, so that the result does not
    /// depend on the machine's fonts. `None` where they are not fetched.
    fn assets() -> Option<(Database, std::path::PathBuf)> {
        let dir = otofu_font::assets_dir()?;
        let mut db = Database::new();
        db.load_fonts_dir(&dir);
        let found = db.faces().any(|face| is_named(face, &["Source Serif 4"]));
        found.then_some((db, dir))
    }

    #[test]
    fn a_chosen_family_is_drawn_at_the_nearest_weight_it_has() {
        let Some((db, dir)) = assets() else {
            eprintln!("skipping: no Source Serif 4 found; run scripts/fetch-assets.sh");
            return;
        };
        let font = UiFont::resolve_in(&db, Some("source serif 4"));
        let file = |name: &str| std::fs::read(dir.join(name)).unwrap();
        // The family has regular and bold: 500 is nearer the first, 600 the second.
        assert_eq!(font.weights[0][0].bytes(), file("SourceSerif4-Regular.otf"));
        assert_eq!(font.weights[1][0].bytes(), file("SourceSerif4-Regular.otf"));
        assert_eq!(font.weights[2][0].bytes(), file("SourceSerif4-Bold.otf"));
    }

    #[test]
    fn a_family_that_is_not_installed_is_the_system_font() {
        let Some((db, _)) = assets() else {
            eprintln!("skipping: no Source Serif 4 found; run scripts/fetch-assets.sh");
            return;
        };
        let missing = UiFont::resolve_in(&db, Some("No Such Family"));
        let system = UiFont::resolve_in(&db, None);
        for (missing, system) in missing.weights.iter().zip(&system.weights) {
            assert_eq!(missing.len(), system.len());
        }
    }

    #[test]
    fn families_are_sorted_once_each_and_the_hidden_are_left_out() {
        let Some((mut db, _)) = assets() else {
            eprintln!("skipping: no Source Serif 4 found; run scripts/fetch-assets.sh");
            return;
        };
        let mut hidden = db.faces().next().unwrap().clone();
        hidden.families = vec![(".Hidden".to_owned(), fontdb::Language::English_UnitedStates)];
        db.push_face_info(hidden);
        let families = families_in(&db);
        assert_eq!(
            families
                .iter()
                .filter(|name| *name == "Source Serif 4")
                .count(),
            1
        );
        assert!(!families.iter().any(|name| name.starts_with('.')));
        assert!(
            families
                .windows(2)
                .all(|pair| pair[0].to_lowercase() <= pair[1].to_lowercase())
        );
    }
}
