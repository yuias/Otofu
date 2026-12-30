# Finale import

Otofu reads Finale's `.musx` files. This document says what is read, what is
not, the choices made where a file does not settle a question, and where the
facts about the format came from.

- **Read only.** Nothing writes `.musx`. Edit the score, then save it as
  `.otofu` or export it as MusicXML.
- **`.mus` is not supported.** That is Finale's older, binary format. It is not
  in the reader's list of extensions, so the command line and the editor refuse
  it by extension, and no code reads it.
- **The `musx` feature is off by default.** `otofu-formats`, `otofu-cli`,
  `otofu-wasm` and `otofu-app` each have a `musx` feature that is not in their
  default features. A default build, including the deployed editor, does not
  contain the reader and does not offer `.musx` in its file pickers.
- **Only the score is read.** A `.musx` can hold linked parts as well as the
  score. They are skipped.
- **Only Finale 25 files were checked.** Every file the reader was tried on was
  written by Finale 25. Files from Finale 26 and later, which can name music
  symbols by SMuFL code point, are handled from the SMuFL glyph names and are
  unverified. See *SMuFL fonts* below.

## Building

```sh
# the command line
cargo run -p otofu-cli --features musx -- render score.musx -o score.pdf
cargo run -p otofu-cli --features musx -- save score.musx -o score.otofu

# the browser module
./scripts/build-wasm.sh -- --features musx

# the desktop editor
cargo run -p otofu-app --features musx
```

A `.musx` then opens like any other file: File › Open in the editors and
`render`, `save` and `inspect` on the command line. The file becomes a document
whose page and system layout come from the file, as a MusicXML import's do.

Without the feature nothing of the crate is compiled in:

```sh
test "$(cargo tree -p otofu-cli -e normal --prefix none | grep -c '^otofu-musx')" -eq 0
test "$(cargo tree -p otofu-cli --features musx -e normal --prefix none | grep -c '^otofu-musx')" -eq 1
```

The reader is the crate `otofu-musx`. It depends on `otofu-format`,
`otofu-model`, `quick-xml`, `thiserror`, `zip` and `flate2`, and on no other
format crate. Its unit and fixture tests run with `cargo test -p otofu-musx`.
They use hand-written EnigmaXML only; no Finale file is in the repository.

To read a folder of your own files as a check, set `OTOFU_MUSX_SAMPLES` to a
`:`-separated list of directories of `.musx` files or of decoded EnigmaXML:

```sh
OTOFU_MUSX_SAMPLES=/path/to/files cargo test -p otofu-musx --test samples samples_read -- --nocapture
```

Each file must read and each score must pass `otofu_document::lint`. The test
writes a table of counts per file under `target/`.

## The container

A `.musx` is a zip archive. Its `score.dat` entry is EnigmaXML, compressed with
gzip and then XORed with a keystream. The keystream comes from a 32-bit linear
congruential generator that starts again from its seed every 128 KiB. The
constants are in `crates/otofu-musx/src/container.rs`, and nowhere else. The
rest of the archive (the metadata and presets) is ignored.

Errors are only for bytes that are not a `.musx`, a `score.dat` that does not
gunzip or is not UTF-8, malformed XML, a root that is not `<finale>`, and a file
with no staff or no measure. Anything else the reader does not understand is
skipped, and the rest of the score is read.

## What is read

### Structure

- **Parts and staves.** One part per instrument. A multi-staff instrument (a
  piano) is one part with several staves. Part names and abbreviations are
  read, and a name Finale hides in the score is kept and not printed.
- **The instrument of a part**, from the id each staff carries (`instUuid`),
  whatever the staff is called. It decides what plays the part and the range it
  is checked against. An id that stands for no instrument of Otofu's table
  (Blank Staff and Mallets among them) leaves the part without one, and so do
  staves of one part that carry different ids. 32 of the ids were compared with
  the staves of Finale 25 files; the other 28 are taken from the list of ids
  alone and are unverified.
- **Brackets and braces** between instruments, as part groups. A multi-staff
  instrument's own brace is left to the engraver.
- **Measures.** Metres (the printed one, where a measure states a display
  metre, and a composite metre's groups), keys, clefs at the start of a
  measure and part-way through it, barlines, repeats with their counts,
  endings, and multi-measure rests.
- **Hidden signatures.** A time or key signature that Finale does not show is
  read as hidden, so the measure keeps its metre and key and the engraver does
  not print them. A measure that shows its metre only when it changes
  (`deltaTime`) hides it where it equals the previous measure's, and shows it
  where it differs or where no measure comes before. That meaning of
  `deltaTime` is inferred from the name and was not checked against a
  document or a file. Its key counterpart is not read.
- **Transposition.** A transposing staff keeps its sounding interval as the
  part's transposition. See *Pitch* below.
- **Empty bars.** A measure with no music is one full-measure rest. On a staff
  that Finale sets to show no rest in empty measures, that rest is hidden.

### Notes and rhythm

- Notes, chords, rests and dots, hidden entries, stem direction overrides, and
  cue notes (an entry Finale shows at reduced size; the notes still sound).
  A layer that Finale always turns one way, alone or beside others (layer 4 of
  some drum parts), gives its stems that direction. Layers that freeze only
  beside others (the usual layers 1 and 2) leave theirs to the voices.
- Tuplets with their ratio, their start and stop, and their number and bracket
  style.
- Beams. Finale states every beam group, so every beamed chord carries its
  beam marks and an unbeamed chord has none. Secondary beam breaks and beam
  stubs are read. A rest inside a group carries the beam on; only the eighth's
  beam crosses it unless the document asks for the deeper ones too. A hidden
  entry that starts a beam ends the group before it. A beam Finale flattened
  comes level: the first chord of its group says so, and the flag on a later one
  alone does nothing.
- Grace notes, each with its value and slash, attached to the next chord of its
  layer in the measure.
- Ties, between the matching notes of consecutive chords, across a barline too.
- Layers 1 to 4 as voices (see *Voices*).
- **Percussion.** A staff in percussion notation names a percussion map, and the
  map gives each instrument its staff position and its heads, one for each kind
  of note value. The notes read as unpitched notes there, with no accidental, and
  the staff has no key signature. The degree stored in such a note is only the
  key Finale plays, so it places a note only when the map does not list the note's
  instrument; it is then counted from middle C, not from the tonic. A head that
  is not one of Otofu's shapes (a circled head, a slashed one) reads as a normal
  head. These positions follow the file and musxdom's reading of it; no page
  printed by Finale was compared.
- **Slash and rhythmic notation**, set by a staff style on layer 1, as the bar
  style of each bar it covers; the notes are read as stored. Rhythmic
  notation over part of a bar takes the whole bar; slashes over part of one are
  not read, since they would hide the notes beside them. A bar with nothing
  in layer 1 gets a full-measure rest there, so that another layer is not the
  one in slashes. The style's choices of what to hide (the `altHide…` flags) are
  not read, so other layers print as written.

### Marks

- **Articulations** from Finale's articulation definitions: staccato, tenuto,
  accent, marcato, staccatissimo and the combinations Finale draws as one glyph.
  A mark Finale hides is dropped.
- **Fermatas**, placed below the note where Finale places them there. Only
  the normal shape is checked; the short, long, very short and very long
  shapes come from SMuFL font rows and are unverified.
- **Breath marks, caesuras, up-bows and down-bows.**
- **Players' signs that Finale stores as characters**: the plus (stopped, and
  left-hand pizzicato), the circle of a harmonic, snap pizzicato and the
  half-stopped circle with a stroke. Of these, only the plus and snap pizzicato
  are on notes in the Finale 25 files tried. The circle is read by its place in
  Finale's articulation library, and the half-stopped character by the SMuFL
  mapping alone. The side Finale gives a sign is not kept: it stands above the
  staff, or below it in a lower voice.
- **Scoops, plops, doits and falls** of three lengths. The characters of
  Finale's Jazz library (two scoops, a medium doit, two short falls and a medium
  one) are read by the SMuFL mapping alone: no note of the Finale 25 files tried
  carries one. Plops and the other lengths come from SMuFL font rows and are
  unverified. Where Finale puts such a curve beside the note is not read.
- **Single-chord tremolos** (three strokes), **trills and turns** written as
  articulation glyphs, **rolled-chord arpeggios** written in the music font,
  and **fingering** (the digits 1 to 5).
- **Glissandi** between two notes, plain or wavy.
- **Slurs.** Slurs Finale draws dashed are read as plain slurs.
- **Custom lines** (Finale's smart lines with a style of their own). The
  style decides what a line reads as, never its number or its name:
  - A dashed line with words (a harmonic line) reads as the words followed by
    a line of dashes. The hooks at its ends are dropped.
  - A solid line with words (a guitar barré line, "CII ____|") reads as the
    words followed by a line bracket. A hook at an end turns the bracket's end
    down for a negative hook length and up for a positive one; an arrowhead or
    no cap leaves a plain end. The engraver starts the line after the words.
  - A solid line with no words and no arrowhead reads as a bare line bracket.
  - A style that draws no line (its line width is zero or missing) or a line
    of one space, with words, reads as the words alone.
  - The words are the style's left text, or its centre text when it has no left
    one. Italic, bold and size read as for expressions; music-font characters
    are dropped, along with a pair of parentheses they leave empty and an
    opening parenthesis left at the end. The font family is not read.
  - A line sits above the staff when both its ends sit at or above the staff's
    top line's height, below it when both sit under the bottom line, and where
    the engraver puts it otherwise or when it hangs on an entry. A line that
    is hidden, runs backwards, joins two staves or has an end that finds no
    event is skipped.
- **Pedal marks.** A custom line whose left text is the pedal glyph reads as
  a pedal down at its start and a pedal up at its end when the right text is
  the release glyph; a solid or dashed line of that style asks for the pedal
  line too. A pedal glyph assigned as an articulation reads as the same
  direction on its entry, a rest included. A hidden one is dropped.
- **Octave lines** (8va and 8vb) read as an octave line over the
  chords it covers: the first chord at or after its start through the last
  chord at or before its end, in any voice of the staff. The notes under it
  move to their sounding pitch (see *Pitch*).
- **Hairpins**, with their own numbers, so that overlapping ones stay apart,
  above or below the staff by the heights Finale gives their ends (as custom
  lines).
- **Dynamics and text expressions.** A dynamic written in the music font reads
  as its letters. Other expressions read as words, with their italic and bold
  and their point size, by the rule the lyric size follows: the size is scaled
  with the staff unless Finale fixes it. A dynamic or an expressive text sits
  above or below the staff by its height (see the table of decisions), not by
  the name of its alignment.
  A line break inside a text reads as one space, because the engraver sets
  text on one line.
- **Tempo marks** read as words plus a metronome mark. A note symbol (the
  Finale 25 files use quarter, eighth and half), its dots, `=` and a rate of
  digits with an optional `c.` make a metronome mark: "Commodo (q = 96)" reads
  as the words "Commodo" and a quarter note at 96, in parentheses as the file
  has them. The rate is kept as written ("c. 90"). The mark goes on the same event
  as the words, and a tempo mark that is only a metronome mark reads as that
  alone. Other forms keep reading as words: a metric modulation ("e = e"), a
  rate with no note symbol ("UP! =150"), a range or a decimal rate. Only the
  first metronome mark of a text is read.
- **Rehearsal marks.** An expression of the rehearsal-marks category reads as a
  rehearsal mark with the text Finale prints. A mark that inserts Finale's
  sequence is numbered per definition, in measure order: letters (A to Z, then
  AA, BB and so on), numbers, or the measure's number. Text around the insert
  is kept ("Letter A"), and music-font characters are dropped. The enclosure
  comes from the definition's enclosure record: a rectangle, a circle (an
  ellipse), or none; any other shape reads as a rectangle. A frame character
  that a text font draws round the mark (the tilde of Finale Copyist Text) is
  removed and gives a rectangle when the definition has no enclosure record. A
  mark shows on the staves its assignments name, as other expressions do, and
  its font, size and bold are not read: the engraver's house style sets it.
- **Lyrics**, verses, sections and choruses, with the syllable position and
  held-syllable extensions.
- **Chord symbols**, with root, bass and kind. A suffix Otofu has no kind for
  reads as the chord's text. Finale's own suffix fonts, sizes and offsets are
  not read; every suffix is set in Otofu's style.
- **Title block.** Title, subtitle, composer, arranger, lyricist and copyright,
  each read only when a page text inserts it. Finale keeps template leftovers in
  those fields otherwise.

### Layout

Finale's page and system layout comes in as `SourceLayout` and as
`Measure::system_break`, as a MusicXML import's does.

- The page size, and the margins of page 1.
- The staff space, from the most common (staff height, system percentage) pair
  in the file, with the page's own percentage. Ties go to the lowest system.
  Systems of another scale are not scaled separately.
- A page drawn at a size other than the score's: the page's size is the one
  most of its systems have (ties to the lowest system), and where it differs
  from the page before's (the score's space before the first page) its ratio
  to the staff space is set as `Measure::staff_size` on the first measure of
  the page's first system. A page at the score's size carries nothing.
- The distances between staves, between parts and between systems, as medians
  over the file's systems. Staff and part distances count in each system's own
  staff spaces.
- The first system's indent, line widths (staff line, stem, leger line, thin
  barline, hairpin and other lines), the grace-note size and the measure
  numbering (every measure, or the first of each system).
- Each verse's, section's and chorus's lyric baseline, as the median over the
  systems that sing it (Finale gives each system its own rows, so a verse sung
  in another passage can sit on an earlier verse's row), and the lyric font
  family.
- The lyric point size: the first verse used states it with `^size`, else the
  lyric font option does. It is read as printed, which is the stated size
  scaled like the staff space (the staff height, the system percentage and the
  page percentage of the system that sets the space), unless the text is
  fixed size (`^nfx` bit 0x40 or the option's `absolute` effect), when it is
  the stated size.
- A system break on the first measure of every system after the first, and a
  page break on the first measure of every page after the first.
- Hidden ("optimised") staves. A system lists the staves it shows. A score
  staff that a system's list leaves out is marked `Measure::hidden_in_source`
  over that system's measures, and the engraver leaves the staff out of the
  system when it is empty there (`HideEmptyStaves::AsSource`, the default).
  A system that lists no staff hides nothing. A staff that Finale hides but
  that holds notes in Otofu's reading stays shown, and so does one staff of a
  part whose other staves show. The staff and part distances are still
  medians over every system, so a system's own spacing is not kept.

## What is not read

Each of these is skipped, and the rest of the score reads normally.

### Not supported, by decision

- **Writing `.musx`.** The format is read only.
- **`.mus`.** Finale's binary format from before `.musx` is not read.
- **Linked parts.** Only the score's own data is read.
- **Playback data:** tempo as a number, the sounds a file assigns to its
  staves, and human playback.

### Later

These are not read yet, and are candidates for later work.

- **Custom key signatures.** A key with accidentals of its own reads as C
  major.
- **A second voice inside a layer.** Finale lets a layer hold two voices. The
  entries of the second are skipped, so the first never overfills its layer.
- **Trill lines and other wavy lines, arpeggio arrows, two-chord tremolos, and
  ornaments other than the trill and the turn.** Segno and coda signs, and text
  repeats (D.S., D.C.), are not read either.
- **Parts of custom lines.** A line with an arrowhead and no words, a line
  drawn with a character other than a space, the continuation and abbreviated
  texts, a right-end text other than the pedal release, an arrowhead, a dashed
  bracket, a line between two staves, and the plain `solidLine` shape are
  skipped. A style with words that leave nothing once the music-font
  characters are dropped is skipped too.
- **Cross-staff notes and beams, tablature**, a staff with fewer than five
  lines, and a percussion map set by a staff style.
- **Independent keys or metres per staff, staff styles other than slash and
  rhythmic notation, and a composite metre with a composite denominator.** A
  measure with one keeps the previous metre.
- **A change of instrument inside the piece.** A part keeps one instrument and
  transposition throughout.
- **Rest positions, beams across a barline, and a clef after a measure's last
  event.**
- **Positions a user dragged:** notes, beams, stems, articulations,
  expressions and the control points of slurs.
- **Shape expressions**, and music-font text other than dynamics (a caesura
  drawn as text, for example).
- **Per-staff staff sizes, and systems of one page at different sizes.** The
  model holds one size per page.
- **The left margin of every system after the first**, and mirrored margins for
  facing pages.
- **Chromatic transposition.**

### Left out because of how Finale stores it

- **Marks, ties and slurs on grace notes**, and lyrics and expressions attached
  to one. A grace note has no address the reader can name, so the item is
  dropped.
- **Glyphs the reader has no row for.** A mark is a character of a font, and a
  (font, code point) that is not in the reader's table is dropped. Known cases:
  note parentheses, handbell marks, a definition Finale draws as a shape, the
  arpeggio segment when Finale does not copy it up the chord, and a dynamics
  character the reader's table lacks.
- **Signs drawn as shapes.** Finale 25's articulation library draws snap
  pizzicato, stress, unstress, double and triple tongue, open, half-stopped and
  fingernails as shapes, not characters. A file that uses the library's own
  signs for these loses them; no file tried does.

## Pitch

Finale stores concert pitch, as a step from the tonic of the key and an
alteration against the key signature. The model stores **written** pitch, so
the reader works the pitch out:

- The staff's written key is the concert key moved by the staff's
  transposition, respelled by Finale's rule when it would need seven or more
  sharps or flats.
- A staff with a written clef of its own reads that clef wherever the staff
  states a clef.
- The part's transposition is taken from the same interval, so the sounding
  pitch is the stored one.
- Accidentals are stored, not computed. An accidental Finale shows is the one
  the note carries, in parentheses if Finale parenthesises it, and one Finale
  does not show is not printed.
- Chord symbols use the written key of their staff.
- Under an octave line Finale stores the pitch as displayed, so the reader
  moves every note of the chords the line covers (all voices of the staff, the
  grace notes of those chords included) by the line's octaves to the sounding
  pitch, and the engraver draws it back nearer the staff.

## Voices

Finale has four layers per staff. Layer *n* is `Voice::number` *n*, on every
staff of a part, including the lower staff of a grand staff. A measure holds
only the layers it has: a measure with layer 2 and no layer 1 has voice 2 only,
unless it is in slash or rhythmic notation.
Finale's own MusicXML export does not always number voices this way (it mostly
numbers a part's voices consecutively, upper staff first, but not in every
file), so a score read here can number its voices differently from that export.

## Choices where the file does not say

The reader follows these defaults. Where a row says unverified, no file or
source settled it.

| Question | What the reader does |
| --- | --- |
| A measure with no barline stated | No barline is drawn (Finale's default). Unverified. |
| A slur with no type | Read as a slur below, Finale's default. Unverified. |
| A tuplet with no number style | The number is hidden. Unverified. |
| A tuplet whose written and sounding lengths are not a simple ratio | The ratio of the two lengths, so the time stays exact. Two quarters in the time of three eighths reads as 4:3, where Finale prints 2. |
| The end of an ending bracket | Hooked when the bracket ends with a line or its ending jumps; open when it takes no jump (a last ending). |
| An expression whose measure position falls between events | It hangs on the event at or before that position, with an offset. Hidden events count. |
| A legacy pickup spacer | A leading hidden rest of its length. |
| Two marks of one kind on an entry | The first is kept. |
| A dynamic with words around the glyph ("subito p") | One `Dynamic` with the words and the letters joined by a space. |
| A tie that finds no end note | The tie is dropped. |
| How a rehearsal sequence counts | Per definition, once per measure: assignments of one definition in one measure (a staff list) share a value. A hidden mark advances the sequence and a part-only one does not. Unverified. |
| A rehearsal sequence past Z | The letter repeats: AA, BB, CC, then AAA. Unverified. |
| A rehearsal mark that prints the measure number | Otofu's measure number (the measure's own number), not Finale's measure-number region. A region that starts after the first measure makes the two differ. Unverified. |
| Staves of a rehearsal or tempo mark that Finale assigns to the top or bottom staff | The first and the last staff of the score, not the top visible staff of each system. |
| A metronome mark in the middle of a tempo text | It reads as a metronome mark and the words around it, and the engraver sets it after the words. No file was seen with one. Unverified. |
| The shape of a frame character | A rectangle. Finale's own shape for it was not checked. Unverified. |
| A dashed custom line with hooks | Dashes, the hooks dropped. Finale's own MusicXML export would write a dashed bracket, which the reader reads as a solid one; the model has no dashed bracket. |
| A custom line with an arrowhead and no words | Skipped. Without its head the line would read as something else. |
| A `solidLine` shape | Not read. The samples hold short, nearly level lines at note height, not a line over the music. |
| A custom line's text | The left text, or the centre text when there is none; continuation, abbreviated and right-end texts are not read, except the pedal release. The style's font family is not read, so the engraver's house style sets the words. |
| Where a custom line or hairpin sits | Above when both ends' heights are at or above zero, below when both are under the staff's bottom line, the engraver's choice otherwise. musxdom's rule; unverified against a Finale render. |
| Where a dynamic or an expressive text sits | Its height is the alignment's reference plus the offsets: the expression baseline for the staff alignments (half the bottom line down, moved by the score's, the staff's and the system's baseline records), zero for a manual or reference-line one, plus the definition's baseline offset and the assignment's vertical offset. At or above the top line it is above, under the bottom line below, and inside the staff the alignment's own side stands. An "or entry" alignment takes the entry's reach instead of the baseline when the expression is aligned to notes, sits exactly on an entry of its staff, and that entry's note or stem passes the baseline; the stem's direction comes from the entry's, the layer's and the staff's settings, else from the entry's own notes, and the rest of a beam group is not weighed. Entry, top-note and bottom-note alignments keep their name's side. Other categories read as before. musxdom's rule; unverified against a Finale render. |
| A hook's direction | A negative hook length turns the end down, a positive one up. Unverified: the samples hold negative hooks only. |
| An octave line over several voices | It covers the first chord at or after its start through the last at or before its end, in every voice of the staff, both ends included. Two-octave lines read as two octaves, though no sample has one. Unverified. |
| Whether a line style draws a line | It does when its width is above zero; a style with no width parameters draws nothing. Inferred from musxdom's default of zero and from the samples, which split cleanly; no Finale render. Unverified. |
| A custom line or hairpin with no measure mark naming it on its start measure | Skipped, as musxdom applies shapes through those marks. The dead shapes in the samples duplicate or overlap live ones (three overlapping pedal marks in one bar of 112, a dead wedge beside a live one in a brass staff) or stand where Finale draws nothing. |
| Grace notes of a covered chord under an octave line | They move with the chord, as the engraver displaces them. Finale's own export leaves the graces before the first covered chord where they are. |

## SMuFL fonts

Finale 26 and later can store a music symbol by its SMuFL code point, in a font
named Finale Maestro, Finale Broadway, Finale Jazz, Finale Ash, Finale Legacy or
Bravura. The reader recognises those fonts by name, with spaces removed, and
reads the code points of SMuFL's articulations (spiccato, soft accent, stress
and unstress among them), players' signs (bowings, harmonic, open string, thumb
position, snap pizzicato, fingernails, stopped, half-stopped, open, double and
triple tongue), scoop, plop, the lip doits and lip falls, fermatas, breath marks, caesuras, tremolo, trill and turn, and
of the note symbols of metronome marks (whole to sixteenth, and the dot). These
rows come from the SMuFL glyph names and are not checked against any file. The
rows of the legacy fonts (Maestro, Engraver Font Set, Broadway Copyist, Jazz,
Engraver Font Extras) come from Finale 25 files; *Marks* above says which
players' signs and curves no note of those files carries.

## Sources

The reader uses facts: element names, what a field means, its units and its
default. No code was copied or translated from any project. The facts came from
these sources, and from observation.

- **Public documentation and MIT or CC0 projects**, read for facts:
  - the EnigmaXML documentation of the Project-Attacca project (MIT);
  - `musxdom`, the object model of the `openmusx` project (MIT), for element
    names, units, defaults and the rules a field follows, for the list of
    percussion note types with their General MIDI keys, and for the list of
    instrument ids (`src/musx/dom/InstrumentUuids.h`);
  - `denigma` by the `openmusx` project and its original by Chris Roode (MIT),
    and the `lua-scripts` library of the Finale Lua project (CC0), which
    publish the container's keystream.
- **`smufl-mapping`** of the `openmusx` project, for facts about which legacy
  Finale font and code point is which SMuFL glyph. Its data files are not
  bundled or copied. Each SMuFL code point is a literal taken by glyph name
  from `assets/fonts/glyphnames.json`.
- **Observation.** The structure of decoded files from Finale 25, and the
  scores they hold, settled what the documents leave open. Those files belong
  to their owners and are not in the repository.
- **Not opened.** The Finale import of MuseScore, which is GPL.
