//! What a file format crate offers the front ends, and nothing about any one format.

use otofu_model::Score;

/// An error from a format crate. Each format keeps its own error type; this is
/// the form it crosses the boundary in.
pub type FormatError = Box<dyn std::error::Error + Send + Sync>;

/// A score and the layout its file declared.
#[derive(Debug, Clone)]
pub struct Imported {
    /// The imported musical content.
    pub score: Score,
    /// The page settings the file declared, where it declared them.
    /// `SourceLayout::default()` for a format that states no layout (MIDI).
    pub layout: SourceLayout,
}

/// One file format, as a front end sees it.
///
/// `Sync` so that a registry can hold the formats in a `static`.
pub trait Format: Sync {
    /// Stable id the front ends use: "musicxml", "midi", "musx".
    fn id(&self) -> &'static str;
    /// The name shown to a user: "MusicXML".
    fn name(&self) -> &'static str;
    /// Extensions read, lowercase, without the dot.
    fn reads(&self) -> &'static [&'static str];
    /// Extensions written; empty for a read-only format.
    fn writes(&self) -> &'static [&'static str] {
        &[]
    }
    /// Reads a whole file. The format tells its own containers apart from the
    /// bytes (MusicXML: the zip signature).
    ///
    /// # Errors
    ///
    /// Returns the format's own error, boxed, when the bytes are not a file of
    /// this format or hold something the format cannot read.
    fn read(&self, bytes: &[u8]) -> Result<Imported, FormatError>;
    /// Writes `score` as a file of `extension`, one of `writes()`, with
    /// `layout` as its page settings. Fields of `layout` that are `None` are
    /// not written.
    ///
    /// # Errors
    ///
    /// Returns an error naming the format when it cannot write `extension`.
    fn write(
        &self,
        _score: &Score,
        _layout: &SourceLayout,
        extension: &str,
    ) -> Result<Vec<u8>, FormatError> {
        Err(format!("{} cannot write .{extension} files", self.name()).into())
    }
}

/// The page and staff size a file declares, in millimetres, the distances
/// between its staves and systems, in staff spaces, the widths of its lines,
/// the size of its grace notes, the size its staves are drawn at, which
/// measures it numbers, and whether its measures carry system or page breaks of
/// their own. Every
/// page/margin/staff/distance/indent/verse-baseline/grace/staff-scale/numbering
/// field is `None` where the file does not say, or says something unusable.
///
/// A reader fills it in, a writer writes it, and a front end folds it into its
/// own layout settings and back.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SourceLayout {
    /// The page's printed size.
    pub page: Option<SourcePage>,
    /// The page's margins.
    pub margins: Option<SourceMargins>,
    /// One staff space.
    pub staff_space_mm: Option<f32>,
    /// The point size of the lyrics.
    pub lyric_size_pt: Option<f32>,
    /// The distances between staves and between systems.
    pub distances: SourceDistances,
    /// Whether any measure of the file starts a new system or page.
    pub system_breaks: bool,
    /// Whether the file's page breaks tell how many pages it was set on, as
    /// those of a program that writes its own layout out do. Not in a file of
    /// Otofu's, which holds the score's breaks and not where its pages end.
    pub states_pages: bool,
    /// How far the score's first system is set in from the left page margin,
    /// in staff spaces.
    pub first_system_indent: Option<f32>,
    /// Each verse's baseline below the staff's top line, in staff spaces:
    /// verse `n` at index `n - 1`, from verse 1 without a gap. Empty where the
    /// file places no verse. Not in verse order of depth: a source can set a
    /// later verse sung in another passage on an earlier verse's row.
    pub lyric_baselines: Vec<f32>,
    /// The step to a verse past `lyric_baselines`, in staff spaces; `None`
    /// below two verses or where the stated verses give no usable step.
    pub lyric_verse_gap: Option<f32>,
    /// The family the lyrics are set in.
    pub lyric_family: Option<String>,
    /// The widths the file draws its lines at.
    pub lines: SourceLineWidths,
    /// The size a grace note is drawn at, as a fraction of a full-sized
    /// note's. Within `(0, 1]`.
    pub grace_size: Option<f32>,
    /// How much larger than `staff_space_mm` every staff is drawn: the
    /// `<staff-size>` that every staff of the score states in its first
    /// measure, as a fraction. `None` where any staff differs or none states
    /// one.
    pub staff_scale: Option<f32>,
    /// Which measures the file numbers, as its first part states it. `None`
    /// where the file says nothing.
    pub measure_numbers: Option<SourceMeasureNumbers>,
    /// The margins of the even pages, where the file mirrors them: `margins`
    /// is then the odd pages' pair, and the even pages' pair has the same top,
    /// bottom and combined left and right, so only the left margin differs.
    /// `None` where the pages share their margins or differ in more.
    pub even_margins: Option<SourceMargins>,
}

/// Which measures a file numbers: MusicXML `<measure-numbering>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMeasureNumbers {
    /// No measure carries a number.
    None,
    /// The first measure of each system does.
    System,
    /// Every measure does.
    Measure,
}

/// A page's printed size, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourcePage {
    /// The page's width.
    pub width_mm: f32,
    /// The page's height.
    pub height_mm: f32,
}

/// A page's margins, in millimetres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceMargins {
    /// Top margin.
    pub top: f32,
    /// Right margin.
    pub right: f32,
    /// Bottom margin.
    pub bottom: f32,
    /// Left margin.
    pub left: f32,
}

/// How far apart a file sets its staves and systems, in staff spaces, each
/// measured from the bottom line above to the top line below.
///
/// A file can restate these per system, and an exporter that lays the page out
/// itself (Finale does) writes the distances it actually drew there, varying
/// from system to system, while the file's defaults keep a house value the page
/// may never use. Otofu's settings hold one number per kind of boundary, so
/// each is the median of the per-system values where there are any, which is
/// the distance most systems were drawn at, and the default value otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceDistances {
    /// Between two systems.
    pub system: Option<f32>,
    /// Between two staves of one part, such as a piano's two hands.
    pub staff: Option<f32>,
    /// Between the last staff of one part and the first of the next.
    pub part: Option<f32>,
    /// From the top margin to the first staff line of every page after the
    /// first: one score-wide number, though a file can state it per page.
    pub top_system: Option<f32>,
}

/// The line widths a source states, in staff spaces, `None` where it does not
/// say or says something unusable.
///
/// Finale exports its one smart-line width as MusicXML line type `ending`, and
/// uses it for the dashes of a words line; so `smart_line` is the width of
/// every smart line that has no type of its own, and the octave and pedal lines
/// take it by assumption (no source measured states them separately).
/// `dashes`, `octave_line` and `pedal` are kept because a source from another
/// program may state them, and `ending` can mean a repeat ending's line there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceLineWidths {
    /// A staff line's thickness.
    pub staff_line: Option<f32>,
    /// A stem's thickness.
    pub stem: Option<f32>,
    /// A ledger line's thickness.
    pub leger_line: Option<f32>,
    /// A thin barline's thickness.
    pub thin_barline: Option<f32>,
    /// A hairpin's line.
    pub hairpin: Option<f32>,
    /// A smart line with no type of its own: see above.
    pub smart_line: Option<f32>,
    /// A words line's dashes only.
    pub dashes: Option<f32>,
    /// An octave line.
    pub octave_line: Option<f32>,
    /// A pedal line.
    pub pedal: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;

    impl Format for Plain {
        fn id(&self) -> &'static str {
            "plain"
        }
        fn name(&self) -> &'static str {
            "Plain"
        }
        fn reads(&self) -> &'static [&'static str] {
            &["pln"]
        }
        fn read(&self, _bytes: &[u8]) -> Result<Imported, FormatError> {
            Ok(Imported {
                score: Score::default(),
                layout: SourceLayout::default(),
            })
        }
    }

    static PLAIN: Plain = Plain;

    #[test]
    fn a_format_is_usable_as_a_trait_object() {
        static FORMATS: &[&dyn Format] = &[&PLAIN];
        let format = FORMATS[0];
        assert_eq!(format.id(), "plain");
        assert_eq!(format.reads(), ["pln"]);
        assert!(format.writes().is_empty());
        assert!(format.read(b"").is_ok());
        let err = format
            .write(&Score::default(), &SourceLayout::default(), "pln")
            .unwrap_err();
        assert!(err.to_string().contains("Plain"), "{err}");
    }
}
