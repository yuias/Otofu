//! The font files the app starts with, read once from the asset directory.

use std::{io, path::PathBuf, sync::Arc};

use otofu_font::{FontError, FontLibrary, SmuflFont};

/// The UI font's weights and the files that hold them.
const UI_FACES: [(u16, &str); 3] = [
    (400, "MPLUS2-Regular.ttf"),
    (500, "MPLUS2-Medium.ttf"),
    (600, "MPLUS2-SemiBold.ttf"),
];

/// The fonts every document opens with.
pub struct Fonts {
    dir: PathBuf,
    /// Bravura and its two metadata files. `SmuflFont` is not `Clone` and a
    /// session consumes one, so each open builds its own from these bytes.
    music: (Vec<u8>, String, String),
    /// The UI font weights that are in the asset directory, for `style.rs`.
    pub ui: Vec<(u16, Vec<u8>)>,
}

impl Fonts {
    /// Errors when there is no asset directory or no usable Bravura in it.
    pub fn load() -> Result<Fonts, FontError> {
        let dir = otofu_font::assets_dir().ok_or_else(|| FontError::Io {
            path: PathBuf::from("assets/fonts"),
            source: io::Error::new(io::ErrorKind::NotFound, "no asset directory"),
        })?;
        let read = |name: &str| -> Result<Vec<u8>, FontError> {
            std::fs::read(dir.join(name)).map_err(|source| FontError::Io {
                path: dir.join(name),
                source,
            })
        };
        let text = |name: &str| -> Result<String, FontError> {
            std::fs::read_to_string(dir.join(name)).map_err(|source| FontError::Io {
                path: dir.join(name),
                source,
            })
        };
        let music = (
            read("Bravura.otf")?,
            text("bravura_metadata.json")?,
            text("glyphnames.json")?,
        );
        // Parsed here once, so that `music` can rely on the bytes being good.
        build_music(&music)?;
        // The UI font is optional: egui's bundled fonts stand in without it.
        let ui = UI_FACES
            .iter()
            .filter_map(|(weight, name)| Some((*weight, std::fs::read(dir.join(name)).ok()?)))
            .collect();
        Ok(Fonts { dir, music, ui })
    }

    pub fn music(&self) -> SmuflFont {
        build_music(&self.music).expect("Bravura was parsed when the fonts were loaded")
    }

    /// The text faces for one document. They are read from disk on each open,
    /// since the lyric family is the document's own.
    pub fn text_for(&self, lyric_family: Option<&str>) -> Arc<FontLibrary> {
        let (faces, _missing) = otofu_font::choose_text_faces(
            otofu_font::text_fonts_in(&self.dir),
            &otofu_font::DEFAULT_TEXT_FAMILIES,
            lyric_family,
        );
        let mut library = FontLibrary::new();
        for face in faces {
            library.insert_text(face);
        }
        Arc::new(library)
    }
}

fn build_music(
    (font, metadata, names): &(Vec<u8>, String, String),
) -> Result<SmuflFont, FontError> {
    SmuflFont::from_parts(
        font.clone(),
        metadata,
        names,
        "bravura_metadata.json",
        "glyphnames.json",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_bravura_and_the_default_text_faces() {
        let Ok(fonts) = Fonts::load() else {
            eprintln!("skipping: no Bravura found; run scripts/fetch-assets.sh");
            return;
        };
        assert!(fonts.music().glyph_id("noteheadBlack").is_ok());

        let library = fonts.text_for(None);
        if !library.has_text_family("Source Serif 4") {
            eprintln!("skipping: Source Serif 4 not found; run scripts/fetch-assets.sh");
            return;
        }
        assert_eq!(library.text()[0].family(), "Source Serif 4");
    }
}
