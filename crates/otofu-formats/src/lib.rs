//! The file formats this build reads and writes. A format is in the build when
//! its cargo feature is on; the front ends find formats only through here.

pub use otofu_format::*;

static FORMATS: &[&dyn Format] = &[
    #[cfg(feature = "musicxml")]
    &otofu_musicxml::FORMAT,
    #[cfg(feature = "midi")]
    &otofu_midi::FORMAT,
    #[cfg(feature = "musx")]
    &otofu_musx::FORMAT,
];

/// Every format in this build, in a fixed order.
pub fn all() -> &'static [&'static dyn Format] {
    FORMATS
}

/// The format that reads `extension` (no dot, any case), if one is in the build.
pub fn reader(extension: &str) -> Option<&'static dyn Format> {
    all().iter().copied().find(|format| {
        format
            .reads()
            .iter()
            .any(|e| e.eq_ignore_ascii_case(extension))
    })
}

/// The format that writes `extension` (no dot, any case), if one is in the build.
pub fn writer(extension: &str) -> Option<&'static dyn Format> {
    all().iter().copied().find(|format| {
        format
            .writes()
            .iter()
            .any(|e| e.eq_ignore_ascii_case(extension))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "musicxml", feature = "midi"))]
    #[test]
    fn formats_are_found_by_extension_in_any_case() {
        assert_eq!(reader("MXL").map(|f| f.id()), Some("musicxml"));
        assert_eq!(reader("mid").map(|f| f.id()), Some("midi"));
        assert!(reader("pdf").is_none());
        assert!(writer("mid").is_none());
        assert_eq!(writer("mxl").map(|f| f.id()), Some("musicxml"));
        assert_eq!(writer("MusicXML").map(|f| f.id()), Some("musicxml"));
    }

    #[cfg(feature = "musx")]
    #[test]
    fn the_musx_format_is_found_when_built() {
        assert_eq!(reader("MUSX").map(|f| f.id()), Some("musx"));
        assert!(reader("mus").is_none());
        assert!(writer("musx").is_none());
    }

    #[cfg(not(feature = "musicxml"))]
    #[test]
    fn a_format_left_out_of_the_build_is_not_found() {
        assert!(reader("musicxml").is_none());
        let ids: Vec<_> = all().iter().map(|f| f.id()).collect();
        let mut expected = Vec::new();
        if cfg!(feature = "midi") {
            expected.push("midi");
        }
        if cfg!(feature = "musx") {
            expected.push("musx");
        }
        assert_eq!(ids, expected);
    }
}
