//! The standard font text runs are set in.
//!
//! Text is not part of the engraved music, so it does not need the SMuFL
//! machinery of [`crate::font`]: every viewer ships the PDF standard 14 fonts,
//! and using one of them keeps text runs out of the embedding path entirely.
//! The price is that the widths needed for alignment are not in any file the
//! renderer reads, so they are tabulated below.

use pdf_writer::{Name, Pdf, Ref};

/// The PostScript name of the standard font text runs are set in.
const BASE_FONT: &str = "Helvetica";

/// Advance widths for Helvetica, in 1/1000 em, indexed by WinAnsi code minus
/// [`FIRST_CODE`].
///
/// The numbers come from the Adobe Core14 AFM metrics (`Helvetica.afm`). That
/// file lists widths against StandardEncoding, where code 39 is `quoteright`
/// and code 96 is `quoteleft`; this table is indexed by WinAnsi code instead,
/// so those two slots hold `quotesingle` (191) and `grave` (333). Do not
/// "correct" them back to the AFM's 222.
const WIDTHS: [u16; 95] = [
    278,  // 32 space
    278,  // 33 exclam
    355,  // 34 quotedbl
    556,  // 35 numbersign
    556,  // 36 dollar
    889,  // 37 percent
    667,  // 38 ampersand
    191,  // 39 quotesingle
    333,  // 40 parenleft
    333,  // 41 parenright
    389,  // 42 asterisk
    584,  // 43 plus
    278,  // 44 comma
    333,  // 45 hyphen
    278,  // 46 period
    278,  // 47 slash
    556,  // 48 zero
    556,  // 49 one
    556,  // 50 two
    556,  // 51 three
    556,  // 52 four
    556,  // 53 five
    556,  // 54 six
    556,  // 55 seven
    556,  // 56 eight
    556,  // 57 nine
    278,  // 58 colon
    278,  // 59 semicolon
    584,  // 60 less
    584,  // 61 equal
    584,  // 62 greater
    556,  // 63 question
    1015, // 64 at
    667,  // 65 A
    667,  // 66 B
    722,  // 67 C
    722,  // 68 D
    667,  // 69 E
    611,  // 70 F
    778,  // 71 G
    722,  // 72 H
    278,  // 73 I
    500,  // 74 J
    667,  // 75 K
    556,  // 76 L
    833,  // 77 M
    722,  // 78 N
    778,  // 79 O
    667,  // 80 P
    778,  // 81 Q
    722,  // 82 R
    667,  // 83 S
    611,  // 84 T
    722,  // 85 U
    667,  // 86 V
    944,  // 87 W
    667,  // 88 X
    667,  // 89 Y
    611,  // 90 Z
    278,  // 91 bracketleft
    278,  // 92 backslash
    278,  // 93 bracketright
    469,  // 94 asciicircum
    556,  // 95 underscore
    333,  // 96 grave
    556,  // 97 a
    556,  // 98 b
    500,  // 99 c
    556,  // 100 d
    556,  // 101 e
    278,  // 102 f
    556,  // 103 g
    556,  // 104 h
    222,  // 105 i
    222,  // 106 j
    500,  // 107 k
    222,  // 108 l
    833,  // 109 m
    556,  // 110 n
    556,  // 111 o
    556,  // 112 p
    556,  // 113 q
    333,  // 114 r
    500,  // 115 s
    278,  // 116 t
    556,  // 117 u
    500,  // 118 v
    722,  // 119 w
    500,  // 120 x
    500,  // 121 y
    500,  // 122 z
    334,  // 123 braceleft
    260,  // 124 bar
    334,  // 125 braceright
    584,  // 126 asciitilde
];

/// The WinAnsi code [`WIDTHS`] starts at.
const FIRST_CODE: u8 = 32;

/// What an unmeasured code is assumed to advance, in 1/1000 em.
///
/// [`WIDTHS`] covers the printable ASCII range only; the accented WinAnsi
/// codes above it are close enough to a lowercase letter for alignment to stay
/// visually plausible.
const DEFAULT_WIDTH: f32 = 500.0;

/// Substitute for anything WinAnsiEncoding cannot represent.
const REPLACEMENT: u8 = b'?';

/// Encodes `text` as WinAnsiEncoding, lossily.
///
/// Characters the encoding has no code for — everything above U+00FF, the C0
/// and C1 control ranges and the codes WinAnsi leaves undefined — become `?`,
/// so that an exotic title degrades into readable text instead of failing the
/// whole render.
pub(crate) fn encode(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| match c as u32 {
            // WinAnsi agrees with Latin-1 outside 0x80..=0x9F, where it puts
            // typographic punctuation that is unreachable from these
            // codepoints.
            code @ (0x20..=0x7E | 0xA0..=0xFF) => code as u8,
            _ => REPLACEMENT,
        })
        .collect()
}

/// The advance of an already [`encode`]d string, in ems.
pub(crate) fn width(encoded: &[u8]) -> f32 {
    let total: f32 = encoded
        .iter()
        .map(|code| {
            // Codes below the table wrap round to an index past its end, so
            // they miss it just like the ones above.
            WIDTHS
                .get(usize::from(code.wrapping_sub(FIRST_CODE)))
                .map_or(DEFAULT_WIDTH, |width| f32::from(*width))
        })
        .sum();
    total / 1000.0
}

/// Writes the font dictionary.
///
/// One of the standard 14 fonts needs no descriptor, no widths and no font
/// program: a viewer is required to know all three already.
pub(crate) fn write(pdf: &mut Pdf, id: Ref) {
    pdf.type1_font(id)
        .base_font(Name(BASE_FONT.as_bytes()))
        .encoding_predefined(Name(b"WinAnsiEncoding"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_survives_encoding() {
        assert_eq!(encode("Allegro (1)"), b"Allegro (1)");
    }

    #[test]
    fn unrepresentable_characters_become_a_question_mark() {
        assert_eq!(encode("A\u{266A}B"), b"A?B");
        assert_eq!(encode("\u{0152}"), b"?");
        assert_eq!(encode("\u{00E9}"), b"\xE9");
    }

    #[test]
    fn widths_come_from_the_metric_table() {
        // Four zeros at 556/1000 em each.
        assert!((width(b"0000") - 2.224).abs() < 1e-6);
        assert!((width(b"") - 0.0).abs() < 1e-6);
        // Above the table, and below it.
        assert!((width(b"\xE9\x01") - 1.0).abs() < 1e-6);
    }
}
