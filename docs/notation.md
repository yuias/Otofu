# Supported notation

What the engraver draws today.

## Staves and systems

- Staves, clefs (including mid-measure clef changes), key signatures, barlines
- Time signatures, among them C, cut C and additive ones such as 3+2/8; free
  time prints none
- Key changes that cancel the previous signature's accidentals; clef, key and
  time changes announced at the end of the line before
- Staves of percussion, with their noteheads
- Braces for multi-staff parts, with barlines running between the staves
- [Changes of instrument](web-editor.md#changing-the-instrument-inside-a-piece)
  inside a part, with the new clef and key and, on later systems, the new short
  name
- Brackets, braces or thin lines that join staves, with barlines carried through
  when the score asks
- Repeat barlines, and bracketed, numbered endings, also with several numbers on
  one bracket (1, 2.)
- Measure numbers at the start of each system after the first,
  raised where the music under one reaches that high
- Multi-measure rests

## Notes and rests

- Noteheads, accidentals (including parenthesised), augmentation dots, ledger
  lines, stems, flags, rests
- Quarter-tone accidentals, in the Stein-Zimmermann forms and as naturals,
  sharps and flats with arrows, also in a key signature that names its own signs
- Beams from the source, or reconstructed from the time signature when the
  source leaves them out; cross-staff beams; the secondary beams broken, and
  beams set level, where the score says so
- Beams over rests where the source writes them: the rest keeps its place and the
  beam moves out to clear it, unless that would lengthen the stems by more than
  an octave, when the rest moves towards the notes, staying in the staff. Beams
  reconstructed from the time signature end at a rest
- Ties, slurs, solid or dashed, and tuplets. A tuplet's number and bracket stand outside the
  fermatas, ornaments, trill lines, bowings and other signs over its notes, and
  move out past a slur or tie that runs through them
- Seconds within a chord set either side of the stem
- Two voices on one staff: rests moved apart; on a second or a unison of unlike
  heads the down-stem chord steps aside, and a unison of like heads shares one
  notehead. On a drum staff, where the lower voice rests with the upper one for
  another value, its rest also steps clear of the upper one's
- Rests moved up or down, and hidden notes and rests that keep their time and
  room
- Grace notes, single and beamed, with a stroke where the score has one
- A bar of one staff in slashes, in place of its first voice, whose notes are
  kept: a stemless slash on each beat (slash notation), or the voice's rhythm
  with slash heads on the middle line (rhythmic notation)
- Cue-sized notes at three quarters of full size

## Markings

- Articulations, spiccato and soft accent among them, fermatas, arpeggios,
  tremolos (single and two-note)
- Trills with wavy lines, mordents and turns with their accidentals
- Dynamics, hairpins, written instructions, placed in one row per side of a
  staff (between the hands on a grand staff, where the dynamics and hairpins
  written under the upper staff and over the lower one share one row unless a
  cross-staff beam or the staves' notes leave no common height); hairpins that
  meet leave a gap, one over a system break is drawn again on each system it
  passes,
  a dynamic written at a bar's end stands before the barline, one on a bar's
  first note starts after the barline rather than centred where the barline
  would run through it (where the barlines of joined staves cross that gap),
  and at a system's start after the clef and signatures, and nothing on
  the row runs past the system's right edge where the last bar has room for
  it; what it cannot hold may stand in up to half the right margin (the
  narrower one where pages are mirrored), and beyond that reaches back over the
  bar before, no further than where the line's music starts
- Italic words of expression that belong to a dynamic ("p dolce") on its line,
  where the next mark leaves room; segno and coda signs outside other words,
  but for those of a jump ("D.S. al Coda")
- Pedal marks: bracket with retake notches, or the word and release sign. A
  bracket cut by a system or page break goes on over every system until the
  pedal comes up, with no hook at the break
- Octave lines
- Fingering, bowing marks, and other players' signs above the staff (below it in
  a lower voice): harmonic, open string, thumb position, snap pizzicato,
  fingernails, stopped, half-stopped, open, double and triple tongue, and stress
  and unstress
- Breath marks and caesuras
- Scoops and plops into a note, and doits and falls out of it in three lengths
- Glissandos and slides, straight, wavy, dashed or dotted, also between two staves
  of a part and over a system break
- Segno and coda signs, metronome marks, boxed and circled rehearsal marks
- Line brackets, solid or dashed, with solid hooks
- Chord names, with the suffix set smaller than the root

## Text

- Title block: title, subtitle, composer, arranger, lyricist, and rights at the
  foot of the page
- Part names in full on the first system and abbreviated after it, over several
  lines when the source breaks them, with flat and sharp drawn as music glyphs
- Lyrics, one row per verse, with hyphens and extender lines
- Text set from the supplied fonts with font fallback per character, kerning
  and ligatures; italic and bold from the source
- SMuFL characters typed into any of these, such as note symbols, accidentals,
  pedal and breath signs, set from Bravura at the size of the text where no
  text font has them: upright on the baseline, accidentals standing on it. One
  that Bravura lacks prints as a missing glyph

## Not supported

- Guitar tablature (fret and string numbers, the `TAB` clef, bends)
- Accidentals finer than a quarter tone and the signs of other systems; a
  MusicXML note with one prints the nearest of the signs listed here, or none
- Margins that change from page to page, other than mirrored left and right
  ones; staff sizes that differ between the
  staves of one system

Notation recognition and recording a performance as it is played are out of
scope. What the desktop app plays of a score is described in
[playback.md](playback.md), and entering notes from a MIDI keyboard in
[midi-input.md](midi-input.md).
