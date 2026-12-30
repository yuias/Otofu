# File formats

Each file format has its own crate and implements one small trait. The CLI, the
browser module and the desktop app find formats only through a registry crate,
so a format can be left out of a build and nothing else changes.

`.otofu` is Otofu's own format (`otofu-document`). It is not a plugin and is
always present.

## The boundary

| Crate | Role |
| --- | --- |
| `otofu-format` | The `Format` trait, `Imported`, `SourceLayout` and its parts. Knows no format. Depends on `otofu-model` only. |
| `otofu-musicxml`, `otofu-midi`, `otofu-musx` | One format each. Each depends on `otofu-format` and `otofu-model` (MIDI and MusicXML also on `otofu-quantise`), and never, as a normal dependency, on `otofu-engrave` or `otofu-document`. |
| `otofu-formats` | The registry: the formats whose cargo feature is on. |

After this split, nothing outside a format crate names that crate in a normal
(non-dev) dependency, except `otofu-formats`. `otofu-model`, `otofu-engrave`,
`otofu-document` and `otofu-session` know no format.

A format answers five questions:

- `id()` is a stable name the front ends use (`"musicxml"`, `"midi"`, `"musx"`);
- `name()` is what a user sees;
- `reads()` and `writes()` list lowercase extensions without the dot; a
  read-only format leaves `writes()` empty;
- `read(bytes)` returns an `Imported`: a `Score` and the `SourceLayout` the file
  declared, or `SourceLayout::default()` for a format that states none;
- `write(score, layout, extension)` returns the file's bytes. The default
  implementation errors, naming the format.

Layout crosses the boundary as `SourceLayout`, never as `EngraveOptions`. It is
the one format-neutral description of page settings, in both directions: a
reader fills it in, `otofu_document::apply_source_layout` folds it into
`EngraveOptions`, `otofu_document::source_layout_of` unfolds `EngraveOptions`
back into it, and a writer writes it.

`otofu-formats` offers `all()`, `reader(extension)` and `writer(extension)`.
Extensions match in any case.

MIDI's import options, its file summary and the quantisation dialog stay
MIDI-specific entry points behind the `midi` feature. They are not part of the
trait.

## Adding a format

1. Create the crate. Depend on `otofu-format` and `otofu-model`. Export
   `pub struct X;` implementing `Format`, and `pub static FORMAT: X = X;`.
2. In `otofu-formats`, add an optional dependency, a feature
   (`x = ["dep:otofu-x"]`), add it to `default`, and add
   `#[cfg(feature = "x")] &otofu_x::FORMAT` to the `FORMATS` list.
3. In each front end (`otofu-cli`, `otofu-wasm`, `otofu-app`), add the same
   feature, forwarded as `x = ["otofu-formats/x"]`.
4. Nothing else needs a change for reading or writing. The CLI looks formats up
   with `reader` and `writer`. The browser module reports them through
   `formats()`, and the editor builds its file pickers and menus from that
   list. The desktop app builds its menus from `all()`.
5. A menu item that belongs to one format is shown only when that format is
   present, and is hidden, not greyed out. A format that reads shows its Import
   item; a format that writes shows its Export item. A submenu with no items
   left is not shown.

A format with a front-end-specific dialog, as MIDI has, adds entry points of
its own behind the feature. In the browser module each has a
`#[cfg(not(feature = "…"))]` twin that returns an error, so the exported names
and the generated type declarations are the same in every build.

## Finale

`otofu-musx` reads Finale's `.musx` files. It reads only: `writes()` is empty,
and nothing writes `.musx`. It does not read `.mus`, Finale's older binary
format, so the command line and the editor refuse that extension.

Its `musx` feature is **off by default** in `otofu-formats`, `otofu-cli`,
`otofu-wasm` and `otofu-app`, unlike `musicxml` and `midi`. A default build, and
so the deployed editor, does not contain it. Build with it on:

```sh
cargo build -p otofu-cli --features musx
./scripts/build-wasm.sh -- --features musx
cargo build -p otofu-app --features musx
```

The reader keeps the score's own data and skips linked parts. Finale's page and
system layout crosses the boundary as `SourceLayout` and `Measure::system_break`,
as MusicXML's does. Only files from Finale 25 have been checked. What is read,
what is left out, the choices made where a file is silent, and the sources the
format's facts came from (MIT and CC0 projects, SMuFL glyph names, and
observation of Finale 25 files) are in [musx-import.md](musx-import.md).

## Cutting a format off

Dropping its cargo feature removes it from the CLI, the browser module and the
desktop app. Nothing from its crate is compiled in, and its menu items and
file-picker extensions go.

```sh
# a CLI without MusicXML
cargo build -p otofu-cli --no-default-features --features midi
test "$(cargo tree -p otofu-cli --no-default-features --features midi -e normal --prefix none | grep -c '^otofu-musicxml')" -eq 0

# a CLI without MIDI
cargo build -p otofu-cli --no-default-features --features musicxml

# the default CLI has no Finale reader
test "$(cargo tree -p otofu-cli -e normal --prefix none | grep -c '^otofu-musx')" -eq 0

# the browser module, with and without MIDI
./scripts/build-wasm.sh -- --no-default-features --features musicxml
./scripts/build-wasm.sh -- --no-default-features --features midi
pnpm -C web run check
```

With every feature off the registry is empty and still builds:
`cargo check -p otofu-formats --no-default-features`.

This does not delete the crate's directory. Dev-dependencies cannot be
optional, and these tests read MusicXML fixtures:

- `otofu-session/tests/schema.rs` and `otofu-session/tests/session.rs`, through
  the `otofu-musicxml` dev-dependency;
- `otofu-document/tests/document.rs` and `otofu-document/tests/versions.rs`,
  through the `otofu-musicxml` dev-dependency;
- the CLI tests `save.rs`, `inspect.rs`, `lyric_font.rs`, `versions.rs`,
  `export.rs` and `formats.rs`, which run the binary on fixture files;
- the desktop app's tests `doc.rs`, `scene.rs` and `menu.rs`.

Deleting the crate means converting these to `.otofu` fixtures, about ten of
them. The tests that run the binary also need a build that has the MusicXML
feature on.

## MusicXML import

`<type>` is optional in MusicXML. A note or rest without one takes the value
and dots that last its `<duration>`, with the `<time-modification>` divided out
where there is one. A rest that fills the bar is the whole-bar rest.

A length that no single value has is written as several, split where the metre
asks: tied notes, or rests. A third of a beat with no `<time-modification>` is
read as a triplet. The lengths of a performance, which are no sum of values,
are not quantised as a MIDI import is: each end is moved to the nearest
sixteenth, or down to a sixty-fourth beside a shorter note, so that the bars
stay full. An unprinted note, or a note inside a tuplet, that no single value
fits takes the longest value that does.

`<alter>` and `<key-alter>` are rounded to a quarter tone. The signs read are
`sharp`, `natural`, `flat`, `double-sharp` (or `sharp-sharp`) and `flat-flat`,
the quarter-tone signs `quarter-sharp`, `three-quarters-sharp`, `quarter-flat`
and `three-quarters-flat`, and the arrowed `natural-up`, `natural-down`,
`sharp-up`, `sharp-down`, `flat-up` and `flat-down`: on a note, in a key's
`<key-accidental>` and in an ornament's `<accidental-mark>`. A pitched note with
any other `<accidental>` prints the sign its pitch asks for, a quarter tone in
the Stein-Zimmermann form, and none where the alteration rounds to none or
passes a double sharp or flat.

Some programs print a quarter-tone sign over an `<alter>` that is missing or in
whole semitones (0, 1, -1). The sign then gives the pitch: to its note, and to
the notes tied to it or unsigned after it on the same line of the bar that state
what it states. A `<key-accidental>` over such a `<key-alter>` does the same in
a key: until the key changes, it gives the pitch to the unsigned notes on its
step, in every octave, that state what the key states and have no sign before
them on their line of the bar. A note with an `<accidental>` that is not listed
above is not an unsigned one. An `<alter>` of a quarter tone is kept even where
the sign says another, and `otofu lint` names the note. A sharp, flat or natural
never changes the pitch, and an export of Otofu's is read as it is written.

MuseScore writes a dynamic typed into a text as a `<words>` of SMuFL's dynamic
glyphs, U+E520 to U+E53D. A run that holds only those and spells a MusicXML
dynamic with them (U+E522 U+E520 is `fp`) is read as that dynamic, and the
other runs of its `<direction-type>` stand beside it, as in "p cresc.". It then
plays, is edited and is written back as a dynamic. A bold run keeps the whole
line as words. MuseScore also writes a `<dynamics>` that it does not print
beside such a text, so one on the same side of the staff at the same moment is
dropped, whatever its letters. Where the text is moved sideways to within two
staff spaces of a `<dynamics>` of the same letters on another note, the two
become one mark at that note. Any other music character stays in the words as
written and is drawn from the music font (see
[notation.md](notation.md#text)). The codes are read by SMuFL's meaning alone,
whatever font the file names: where an older music text font used one of them
for another sign, SMuFL's sign is printed, and one in U+E520 to U+E53D is read
as a dynamic.

A `<slur>` or a `<bracket>` whose start has a `line-type` of `dashed` or
`dotted` is drawn in dashes. The `line-type` of a `<tied>` is not read.

A file with no `<accidental>` anywhere has the signs written from its pitches
and keys, as a MIDI import does: some programs write `<alter>` alone. A file
that states even one is taken as it is, in every part, and so is a file whose
`<software>` is Otofu, since an export states what the score prints.

The marks on a note are read from `<articulations>` and `<technical>`, in the
order the file lists them: staccato, staccatissimo, spiccato, accent,
strong-accent, tenuto, detached-legato (as staccato and tenuto), soft-accent,
stress, unstress, scoop, plop, doit, falloff, breath-mark and caesura; up-bow,
down-bow, harmonic, open-string, thumb-position, snap-pizzicato, fingernails,
stopped, half-muted, open, double-tongue and triple-tongue. Any other child of
the two is dropped.

- A `<harmonic>` is the circle; natural or artificial is not kept. One with
  `print-object="no"`, `<base-pitch>` or `<touching-pitch>` is no mark, since
  such a note has a diamond head instead.
- The `line-length` of a `<doit>` or `<falloff>` is short, medium or long, and
  one that is missing or anything else is short. That of a `<scoop>` or `<plop>`
  is not read, nor are the `line-shape`, `line-type` and dashes of the four.
- A note whose length is no one value is read as tied pieces: a doit or falloff
  goes to the last, as a breath mark does, and a scoop or plop to the first.
- `placement`, and the `smufl` glyph of `stopped`, `half-muted` and `open`, are
  not read.
- The model holds the marks on the chord: those of its first `<note>` are read
  and written. Those of a later note, of a grace note or of a rest are dropped.

A part takes its instrument from `<instrument-sound>` where every
`<score-instrument>` of the part names the same sound, and that name is exactly
the one an instrument of Otofu's table has in MusicXML's list of standard
sounds. A part with several sounds, as a drum part has, one with any other name
(`wind.reed.clarinet`, which states no key) and one with no sound has none, and
is played and checked by its name. `<instrument-name>` is not read for this.

A part may change instrument inside the piece. Every `<transpose>` is read, and
every `<instrument-change>` whose `<instrument-sound>` names an instrument of
the table, in a `<sound>` of the measure or of a `<direction>`. Written pitches
and keys are taken as they stand; only what sounds changes.

- A change starts at a barline: what is stated at the start of a measure holds
  from it, what is stated further in from the next one. Of two statements in one
  measure the later in time holds, whichever voice comes first in the file.
- What the first measure states at its start is the part's own, and where it
  states two the earlier in time. A `<transpose>` that first appears later does
  not reach back: the part is at concert pitch up to there.
- A statement of the instrument, transposition and short name in force already
  is no change. Going back to the part's own transposition, with no instrument
  or the part's own named, is the part's own again.
- A new transposition with no instrument named leaves the instrument to be told
  by the part's name. In a part that holds an instrument the name counts only
  where it tells one of the same family, as a clarinet in A is to one in B♭;
  otherwise the instrument is not known there.
- In a measure that states a `<transpose>` or an `<instrument-change>`,
  `<part-abbreviation-display>` is the short name from there on, and one with
  `print-object="no"` or no text prints none. Elsewhere it is not read.
- A `<transpose>` with a `number` other than 1 is not read: a part has one
  instrument on all its staves. Only where the first measure has none without a
  number or numbered 1 does its first one stand for the part.
- A part that declares several `<score-instrument>` has no `<instrument-change>`
  read, since one there changes one of them; its transpositions are still read.
  The `<instrument>` of a note makes no change either, so a part of several
  instruments playing together stays one.
- An `<instrument-change>` with no `<instrument-sound>` is not read.
- A part that states no sound of its own and names one in a change takes the
  instrument its name tells, where a "Bass" with no words to sing and no
  transposition is the double bass.

## MusicXML export

`otofu export score.otofu -o score.musicxml` writes MusicXML 4.0
`score-partwise`. The extension of the output picks the form: `.musicxml` is
plain text and can be diffed; `.mxl` is the compressed container. The input may
be a saved document or any file the build reads. `--part <ID>` writes one part
on its own, named by the source id `otofu inspect` lists. The editors' File ›
Export › MusicXML… writes `.musicxml`, and Compressed MusicXML… on the web (or
an `.mxl` name in the desktop save panel) writes `.mxl`, of the view shown: the
whole score, or the one part when a part view is shown.

`.xml` is read but not written. Writing `.otofu` is `otofu save`, not `export`.

### The round trip

Reading an export back gives a score equal to the one written, for everything
the model holds. The comparison is canonical JSON: node ids, the id counter and
the order of spanners are left out, and every other serialised field is
compared exactly. It is checked over every file in
`crates/otofu-musicxml/tests/fixtures/` by `every_fixture_round_trips`, and over
local sample files: set `OTOFU_ROUND_TRIP_SAMPLES` to a `:`-separated list of
directories of absolute paths and run

```sh
cargo test -p otofu-musicxml --test round_trip samples_round_trip -- --nocapture
```

There are three exceptions. A part whose `source_id` is not a valid, unique XML
name is written as `P<n>` and reads back with that id. A part with an instrument
that MusicXML has no way to state here (Percussion, Synthesizer, or any on a
part with unpitched notes that does not change instrument) reads back without
it; a Finale score with drums is one. A change of instrument that no `<instrument-change>` can name reads back
without its instrument (see below).

Output is deterministic: writing the same score twice gives the same bytes,
and no encoding date is written.

### What is written

Every part, staff, voice and event the model holds, with its notations,
directions, chord names, lyrics, spanners (ties, slurs, octave lines, trill
lines, glissandi), measure marks (barlines, repeats, endings, multiple rests),
slash and rhythmic notation, part groups and the score's title, subtitle,
composer, arranger, lyricist and rights. Each `Duration`, `Key`,
`TimeSignature` and the rest is written by an exhaustive match, so a variant
added to the model fails to compile until the writer handles it.

Slash and rhythmic notation are `<measure-style><slash>`, numbered with the
staff: a `start` where the style begins or changes, with `use-stems="yes"` for
rhythmic notation and `use-dots="yes"` for slashes in a compound metre, and a
`stop` on the first bar without it. The notes under it are written as the model
holds them. Reading, one without a `number` covers every staff of the part, one
left open runs to the part's end, and one stated after the start of a bar counts
from the next bar. `<slash-type>` and `<except-voice>` are neither read nor
written, so another program may print or hide a second voice differently.

A part that holds an instrument declares it as a `<score-instrument>`, with the
instrument's English name and its `<instrument-sound>`. A drum part declares
its drums instead. One that changes instrument inside the piece declares both,
so that an `<instrument-change>` has an instrument to name; reading such a part,
the `<score-instrument>`s that state a drum key are passed over. A Percussion
part that changes instrument declares it without a sound name for the same
reason.

A measure where the instrument changes states its `<transpose>`, concert pitch
included, and a `<sound><instrument-change>` with the new instrument's sound.
The change names the part's `<score-instrument>`, so a part that declares none
writes the transposition alone. The change's short name is written in the
measure's `<print>`: one of its own as `<part-abbreviation-display>`, an emptied
one as that element with `print-object="no"`, and none where the change prints
the part's own.

Writing follows what the reader reads, so that the round trip holds:

- A quarter tone is a decimal `<alter>` or `<key-alter>` (0.5, -1.5), and its
  sign is written under the name it is read by.
- The marks on a chord are written in the order it holds them, each run of one
  sort as a `<technical>` or `<articulations>` group of its own. A `<doit>` or
  `<falloff>` always states its `line-length`.
- A dynamic whose text is a MusicXML dynamics name is written as that element,
  and any other text as `<other-dynamics>`. D.S., D.C., Fine and To Coda are
  words, with no `<sound>`.
- A hidden rest is a `<note print-object="no"><rest/>` with its own type, not a
  `<forward>`. The reader would otherwise split a forward's gap again, and not
  necessarily as the model holds it.
- A tied note that is a cue without sound (`<cue/>`) carries `<notations><tied>`
  and no `<tie>`, because the schema allows no `<tie>` on a `<cue/>` note.
- A small note that still sounds is written as `<type size="cue">` without
  `<cue/>`.
- Slurs, octave lines, trill lines and glissandi each get the lowest `number`
  that is not open in their kind, so overlapping spans never share one.
- A dashed slur or line bracket states `line-type="dashed"` on its start, and a
  solid one states no `line-type`.
- Title and subtitle are written as typed credits as well as identification
  fields, so a subtitle with no title survives.
- A direction or chord name sits immediately before the event it belongs to,
  with an `<offset>` when it is not at the event's start. `shift` is written as
  `relative-x`, never `default-x`.

### What is left out

- `score-timewise` output, playback data (tempo, jumps, the sounds chosen for
  playback, MIDI channels) and `<listening>`. The exceptions are the drum an
  unpitched note sounds as, written as `<midi-unpitched>` on an instrument of
  the part, and the `<instrument-change>` above, which is all `<sound>` holds.
- Engraved positions: `default-x` on notes, stem lengths and beam slopes.
- The cue-note size. `SourceLayout` has no field for it and the reader does not
  read `<note-size type="cue">`, so the cue size set in the engraving options
  does not survive an export.
- The breaks Otofu's own engraver chose, which are not score data. See the
  layout policy below.

### Layout policy

The export writes the page settings the document holds, from
`source_layout_of(&document.options)`:

- in `<defaults>`: scaling, page size, margins (and the even pages' margin where
  the document mirrors them), distances between staves and systems, line
  widths, grace-note size and the lyric font;
- in measure 1's `<print>`: the first system's left margin, and the choice of
  measure numbers (in the first part only);
- `<staff-size>` in each staff's first measure when the layout states a scale,
  and on each measure where the model's staff size changes;
- on every `<lyric>`: `default-y`, from the verse baselines;
- the model's own `Measure::system_break`, because that is score data: a system
  break as `<print new-system="yes">`, a page break as `<print new-page="yes">`
  and a measure held on the system before as `<print new-system="no">`.

It does not write the breaks Otofu's engraver chose. Reading such a file back
would put a `system_break` on measures that had none, so the round trip would
no longer be equal, and `export` would need fonts and an engraving pass. A
numbering of every n-th measure with n other than 1 has no MusicXML form and is
not written. A layout with no value for a field writes nothing for it, and an
empty layout writes no `<defaults>`.

A part written on its own (`--part`, or an export from a part view) holds that
part's breaks in those elements, and none of the score's breaks or page staff
sizes. Read back, the part's breaks are the breaks of the score in that file.
A file of the whole score holds no part's breaks. The writer takes a break from
the first staff of each part.

### What no MusicXML maps back to

Some model states have no MusicXML form that the reader reads back as the same
state. No fixture reaches any of them, and the writer writes the model as it is
without a check or an error. A score edited into one of these states is
written, but is not promised to read back equal. For each, the form it reads
back as, where there is one:

- **A chord whose duration is the measure or an exact tick count.** Written as
  `<duration>` without `<type>`; it reads back as the written values that last
  it, tied where no single one does.
- **An exact-length rest** that is visible, is a 256th or longer, is last in its
  voice or carries any mark. It is written as `<forward>`, so it reads back as
  hidden spacing.
- **A measure held on the system before.** `new-system="no"` is not read,
  because programs write it without meaning it, so it reads back with no break.
- **A part's own breaks, in a file of the whole score.** They are not written.
- **A staff size on a measure that does not start a source page.** It reads
  back at the next page start.
- **A staff size on the first measure** (a Finale page 1 at a size other than
  the score's). It reads back folded into the layout's scale, with the later
  ratios taken against it. The pages draw the same, but the model is not equal.
- **A clef change at the start of the bar, or on a staff with no clef yet.**
  It reads back as the bar's opening clef.
- **A direction pointing before the start of its bar, or one with a positive
  offset on an event that is not its staff's last.** It reads back clamped
  into the bar.
- **A chord name with a shift, a height or an alignment; a hairpin, dashes,
  bracket or pedal with a height or alignment; a shift or height above 1000
  tenths.** These are not read, so they read back as zero or absent.
- **A words size outside 1-100 pt.** It is not read, so it reads back absent.
- **A chord shifted to another staff with no beam crossing the staves, where no
  voice numbered alike is in its way there.** It keeps its moment and reads back
  in a voice of the staff it is drawn on, with no shift.
- **A tuplet style without a tuplet start; tuplet marks on a chord of a
  tremolo pair; a tremolo on both chords of a pair.** The reader drops them.
- **A fermata with no placement.** It reads back upright.
- **A flat beam.** `<beam>` states no slope, so it reads back with the slope
  Otofu gives its notes.
- **A sounding-cue flag on a note that is not a cue.** It reads back as an
  ordinary note.
- **Measure state the reader never produces:** a left barline other than none or
  a repeat start, a right barline of repeat start, a repeat count without a
  repeat end, a multiple rest of 0, a break on the first measure, a closing
  clef on any measure but the last, and number, key, time, barline, ending,
  repeat or break that differ between the staves of one part.
- **Voices out of order, with duplicate numbers, with number 0, or empty, and
  parts whose staves have unequal measure counts.** For unequal counts a staff
  writes no notes in a measure it lacks.
- **Spanners that no pairing reproduces:** a tie that ends before it starts,
  any other curve whose end sorts before its start (a glissando from a grace
  note to its own principal, from voice 2 to voice 1 or from staff 2 to
  staff 1 in one bar), a tie between different placements, an octave line or glissando with a placement, an octave count of
  0 or beyond 3 either way, an end of the wrong kind, and an octave stop where
  the start's voice has an earlier chord in the stop's bar.
- **Text the reader trims or drops:** strings that are empty, have edge
  whitespace or contain newlines; an empty custom key or empty metre groups; a
  part group of one part or fewer, or groups not ordered by first part; lyrics
  not sorted by number.
- **A duplicate source id, or one that is not a valid XML name.** See the round
  trip above.
- **A change of instrument that no `<instrument-change>` can name:** one to an
  instrument with no sound name, or any in a part that declares no instrument
  (its instrument has no sound name, or neither the file nor its name tells
  one). It reads back without the instrument. If it also transposes as the
  stretch before it, it reads back as no change, or with the instrument before;
  if as the part's own, as the part's own. Reading a file can produce this,
  where a part whose name tells no instrument changes to one. Where the change
  turns the part to drums, which its percussion clef shows, it reads back as
  one to Percussion.
- **A change back to the part's own that writes the part's short name out**
  reads back as stating none. **A change that only takes back a short name of
  its own**, with the instrument and transposition of the stretch before it,
  reads back as no change.
- **An instrument with no sound name (Percussion, Synthesizer), and the
  instrument of a part with unpitched notes that changes none** (a Drum Set).
  Nothing is written for it, so the part reads back with no instrument. Unlike
  the states above, reading a file can produce these.

### Validation

```sh
scripts/validate-musicxml.sh FILE.musicxml...
```

It checks files against the MusicXML 4.0 schema with `xmllint`. The schema is
not stored in the repository: it is published under the W3C Community Final
Specification Agreement, so the script fetches `musicxml.xsd`, `xml.xsd` and
`xlink.xsd` once from the W3C `musicxml` repository at the commit of the
`v4.0` tag, into `target/musicxml-schema/`, which git ignores. Delete that
directory to fetch it again. The script rewrites the imports of `musicxml.xsd`
to the local copies so that validation runs offline. It exits 0 when all files
are valid, 3 when any is invalid, 5 when the schema does not compile and 2 when
no file is given. If `xmllint` or `curl` is missing it says what to install and
installs nothing.

Exports are valid. The round-trip tests write their exports to
`target/round-trip/`, and

```sh
scripts/validate-musicxml.sh target/round-trip/*.musicxml
```

validates them all. The fixtures themselves are not all valid. The reader
tolerates some input the schema rejects (elements out of order, a duration of
0, a tremolo without a stroke count, a `display-step` with no octave, a beam
value that is not defined), so validation is for what Otofu writes, not for
what it reads.

A `.mxl` is a zip archive with three entries, in this order: `mimetype` (stored,
not compressed, exactly `application/vnd.recordare.musicxml`, 34 bytes and no
newline), `META-INF/container.xml` naming the score, and the score as
`score.musicxml`. Entry timestamps are fixed, so the archive is deterministic.
`container.xml` validates against `container.xsd` from the same schema
repository, which the script does not fetch.

No other notation program is part of these checks. Opening an export in
MuseScore, Finale, Sibelius or Dorico is a manual check.
