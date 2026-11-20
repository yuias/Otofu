//! The font files the app starts with, read once from the asset directory.

use std::{io, path::PathBuf, sync::Arc};

use otofu_font::{FontError, FontLibrary, SmuflFont};

/// The fonts every document opens with.
pub struct Fonts {
    dir: PathBuf,
    /// Bravura and its two metadata files. `SmuflFont` is not `Clone` and a
    /// session consumes one, so each open builds its own from these bytes.
    music: (Vec<u8>, String, String),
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
        Ok(Fonts { dir, music })
    }

    pub fn music(&self) -> SmuflFont {
        build_music(&self.music).expect("Bravura was parsed when the fonts were loaded")
    }

    /// The fonts for one document: its text faces and Bravura. The text faces
    /// are read from disk on each open, since the lyric family is the
    /// document's own. Bravura is in the library because a backend that
    /// writes the whole drawing looks the music font up there.
    pub fn library_for(&self, lyric_family: Option<&str>) -> Arc<FontLibrary> {
        let (faces, _missing) = otofu_font::choose_text_faces(
            otofu_font::text_fonts_in(&self.dir),
            &otofu_font::DEFAULT_TEXT_FAMILIES,
            lyric_family,
        );
        let mut library = FontLibrary::new();
        for face in faces {
            library.insert_text(face);
        }
        library.insert(self.music());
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

        let library = fonts.library_for(None);
        if !library.has_text_family("Source Serif 4") {
            eprintln!("skipping: Source Serif 4 not found; run scripts/fetch-assets.sh");
            return;
        }
        assert_eq!(library.text()[0].family(), "Source Serif 4");
    }
}
