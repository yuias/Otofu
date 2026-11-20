# Otofu

A music engraving engine, a command line that prints from it, and a notation
editor in the browser built on the same engine.

## Goals

Two, and the project is aimed at both:

1. **Print a high-quality score as PDF.** A command line reads MusicXML or
   MIDI and engraves it; the measure of success is the printed page, against
   what a professional engraver would set.
2. **A notation editor in the shape of Finale.** In the browser first, then as
   a desktop application for macOS and Windows, both over the same engine.

They share everything below the interface. The engine is a library with no user
interface dependency at all: the engraver knows nothing about PDF, and neither
knows anything about the editor. That is what lets the same layout serve a
print run and a page being edited.

```sh
./scripts/fetch-assets.sh
cargo run -p otofu-cli -- render score.musicxml -o score.pdf
cargo run -p otofu-cli -- render performance.mid -o performance.pdf
cargo run -p otofu-cli -- render score.otofu -o score.pdf
cargo run -p otofu-cli -- export score.otofu -o score.musicxml
```

`render`, `inspect`, `save` and `export` take a saved `.otofu` document as well
as a MusicXML or MIDI file. A document is engraved with the settings it holds;
a layout flag such as `--paper` changes only the setting it names, on a document
as on a file. `--no-source-layout` has no effect on a document, which has no
source file to ignore.

A MIDI file is a performance rather than a score, so it is quantised on the way
in. What that decides, and every default it decides it with, is in
[docs/midi-import.md](docs/midi-import.md). A build with the `musx` feature, off
by default, also reads Finale's `.musx` files (read only, not `.mus`); what is
read and what is not is in [docs/musx-import.md](docs/musx-import.md).

Each file format is its own crate behind one trait, and a build includes the
formats whose cargo feature is on. `otofu export` writes a score as MusicXML
(`.musicxml`) or compressed (`.mxl`). How the export is written, what it leaves
out, how to add a format or cut one off, and how to validate an export is in
[docs/formats.md](docs/formats.md).

A `.otofu` file carries a format version. Older files are migrated when they
are opened and newer ones are read as far as this build can. How, and what to
do when changing the model, is in
[docs/document-versions.md](docs/document-versions.md).

## Crates

| Crate | Role |
| --- | --- |
| `otofu-model` | Score data model: parts, measures, voices, chords, durations, pitches |
| `otofu-format` | What a file format offers the front ends |
| `otofu-formats` | The formats compiled into this build, one feature each |
| `otofu-musicxml` | MusicXML import and export |
| `otofu-musx` | Finale `.musx` import (read only), behind the `musx` feature |
| `otofu-quantise` | Writing a performance's onsets and lengths as notated rhythm |
| `otofu-midi` | MIDI file import, on top of the quantiser |
| `otofu-font` | Font loading: SMuFL metadata, glyph metrics, anchors, outlines |
| `otofu-engrave` | Layout engine: spacing, staff placement, line and page breaking |
| `otofu-drawlist` | Backend-agnostic drawing primitives |
| `otofu-render-svg` | SVG output |
| `otofu-render-pdf` | PDF output with embedded, subsetted fonts |
| `otofu-document` | The save format: a score and its settings as one file |
| `otofu-session` | A document being edited: its pages, its undo stacks, and what a click lands on |
| `otofu-cli` | The `otofu` command |
| `otofu-app` | The editor as a desktop application |
| `otofu-wasm` | The engine as it is reached from JavaScript |

The dependency arrow only ever points from the front end towards the model: the
engraver knows nothing about output formats, and a backend knows nothing about
music.

## The browser build

```sh
./scripts/build-wasm.sh
```

It needs the `wasm32-unknown-unknown` target and `wasm-pack`, which carries the
matching `wasm-bindgen` with it so the bindings cannot fall out of step with the
crate. The script says what to run for either and installs nothing itself.

The engine compiles to WebAssembly and is driven from JavaScript through a thin
shell: JSON in, a call, JSON out. The front end fetches the font files and hands
the bytes over at startup, so nothing inside the engine is asynchronous and
nothing calls back out of it.

It opens a document rather than a MusicXML file, which is what
`cargo run -p otofu-cli -- save score.musicxml -o score.otofu` writes: the score
and the settings it is engraved with, in one file.

It holds the document being edited and the front end holds no score state at
all. Commands go in and the answer is which page numbers now differ, so that
only those are drawn again. A click goes the other way: a point on a page comes
back as the thing in the score it landed on.

The bindings land in `web/src/wasm` and are not committed: they are built from
the crate, and a checked-in copy could only ever disagree with it.

What draws the pages is `web/`, a Svelte application with its own Node
toolchain and its own `.gitignore`; see the README there. Keeping the Node
toolchain to its own directory is what lets one repository hold both the web
and the Rust builds without either knowing about the other.

### Deploy

The browser build is served on `otofu.rly3h.app` by the `otofu` Cloudflare
Worker, as static assets only (`web/wrangler.jsonc`).

```sh
cd web
npx wrangler login   # once
npm run deploy       # wasm + Vite build, then wrangler deploy
```

For deploys on push, connect the repository in Workers Builds with the settings
noted at the top of `scripts/cloudflare-build.sh`. That script installs Rust and
wasm-pack and fetches the fonts, since the build image has none of them.

## The desktop app

The editor also runs as a desktop application for macOS and Windows, built on
the same engine. It reads the fonts that `scripts/fetch-assets.sh` downloads.

```sh
./scripts/fetch-assets.sh
cargo build -p otofu-app
cargo run -p otofu-app
```

`./scripts/package-macos.sh` builds a release and lays out
`target/package/Otofu.app`, with the fonts and their licences inside, so that
the bundle runs with no repository around it. On Windows,
`.\scripts\package-windows.ps1` does the same into `target\package\Otofu\`:
`otofu-app.exe` with `assets\fonts` beside it. Neither is signed or notarised.

The window tests compare against snapshot images in
`crates/otofu-app/tests/snapshots/`, which are git-ignored: a missing image is
written on the first run (the test passes), an existing one is compared, and
`UPDATE_SNAPSHOTS=1` replaces it.

`crates/otofu-app/icon/` holds the app icon, the web editor's mark. After
editing `otofu.svg`, `cargo run -p otofu-app --example icon` regenerates
`Otofu.icns` (it needs macOS's `iconutil`) and `otofu.ico`.

## Page layout

How a score meets the paper is one value, `EngraveOptions`, grouped the way a
reader would change it: the paper and its margins, how large one staff space is
drawn, and how the staves and systems stack. The vertical gaps are a hierarchy
— two staves of one instrument, then two instruments of one family, then two
families, then two systems — and the page is filled by spreading whatever
height is left over between the systems, up to a ceiling.

Music does not stop at the staff — a run of ledger lines or a dynamic reaches
past it — so a page is filled and divided by its ink rather than by its last
staff line. Where that costs a page a system, the whole score is re-drawn a
little smaller until the page count is the one it started with, down to a floor
the style sets. The top margin is the exception: it fixes where the first staff
line goes, not where the topmost ink lands, so that the staff sits at the same
height on every page. Two systems keep clear only of ink that stands over the
same part of the line, never closer than the system gap: a low note at the start
of one system and a hairpin near the end of the next may share height.

A page may also close the gaps between its staves and between its systems to
take one more system, down to floors the style sets in staff spaces, but only
where that saves the score a page, and before any staff is made smaller. A gap
the style already sets below its floor is left as it is. `--least-gaps
STAFF,PART,GROUP,SYSTEM` sets the four floors (the default is 4.5,6.5,7.7,7.7),
and `--no-shrink` turns this and the shrinking off.
An imported score keeps the distances its file sets between staves and systems.

Horizontal spacing grows with the logarithm of a note's duration rather than in
proportion to it, so that a whole note is not four times the width of a quarter.
The curve is Finale's: a quarter gets three and a half staff spaces and each
doubling of the note value multiplies that by the golden ratio, which makes an
eighth 2.16, a sixteenth 1.34 and a half 5.66. How many measures a system
holds falls out of that rather than being fixed.

Each staff, and each verse of lyrics, keeps clear only of its own ink, so a
busy accompaniment does not push a vocal line apart or the other way round. A
system may close below its natural spacing, down to 0.65 of it, to take one more
measure; ink never moves closer than it would at natural spacing. A MusicXML
file that breaks its own systems keeps those breaks, and a source system too
wide for the line is split into even lines. `--clearance all-staves`,
`--least-stretch 1` and `--system-breaks own` bring back the older behaviour,
and `--no-source-layout` drops the source's page size, margins, staff size,
lyric size and font, staff and system distances, first-system indent, verse
positions, line widths, grace-note size, measure-number choice and breaks. The
source's lyric font is used only where its family is among the text fonts in
the asset directory; otherwise lyrics are set in the document's text fonts.

Two more settings come from a source file that states them. Where every staff
of the score gives the same `<staff-size>` in its first measure, the whole score
is set at that size, and the distances between staves, systems and parts grow
with it. Where the file mirrors its margins, the even pages take their own left
margin and keep the odd pages' line width. The score's choice of measure
numbers (none, the first measure of each system, or every measure) is read from
its first part. A staff size that differs between staves or changes later in the
score, and margins that differ from page to page in more than the left side, are
not read.

Beside the systems stand the names: a part's outside whatever group symbols
already reach past its staves, and a family's outside the part names it holds.
Families at one nesting level share a column, so the sections of a score line up
with each other rather than each starting wherever the names below it happened
to end. They are written in full on the first system and abbreviated after it,
and the indent a system is set in by is measured from the names themselves —
a long name widens the indent instead of running into the margin.

The command line exposes the few of these a one-off render wants; anything not
given follows the built-in style.

```sh
cargo run -p otofu-cli -- render score.musicxml -o score.pdf     --paper a4 --staff-size 1.75 --margin 20 --systems-per-page 5
```

## Units

Everything is laid out in **staff spaces** — the distance between two adjacent
staff lines — with the origin at the top-left of the page and `y` growing
downwards. Physical size enters in one place only, on a page: how large the page
is in millimetres and how large one staff space is. A backend converts to points
or pixels at the very end, so the same layout prints at any resolution.

This also matches SMuFL, whose font metadata is defined in staff spaces, and it
is why one em of a music font is exactly four staff spaces.

## Assets

No font is vendored into this repository. `scripts/fetch-assets.sh` downloads
them into `assets/`, which is ignored by git; set `OTOFU_ASSETS_DIR` to keep
them somewhere else. Every one is under the SIL Open Font License, and each
licence text is downloaded alongside its font.

Bravura and the SMuFL glyph registry are what the engraver needs, and nothing
renders without them. The text fonts are optional: a score whose text is plain
ASCII renders without any of them, in one of the PDF standard fonts. By default
Source Serif 4 sets the Latin and Source Han Serif JP the Japanese, a serif
pairing as a score conventionally is; Overused Grotesk and Source Han Sans JP
are fetched alongside them for a score that wants a sans instead. `--text-font`
names the families to try, in order, and matches them against what the asset
directory holds, so any other face can be dropped in beside them and asked for
by name.

The desktop app's interface font is not one of these: it is the operating
system's UI font, found at run time, or an installed family chosen in Settings.

## Building

```sh
cargo build
cargo test
```

Tests that need a font skip themselves when `assets/` is missing.

Engraving is pinned by regression tests that compare a textual dump of the
layout — every glyph, line and position — against expected files under
`crates/otofu-engrave/tests/golden/`. After a deliberate change to the engraver,
regenerate them and read the diff before committing:

```sh
OTOFU_UPDATE_GOLDEN=1 cargo test -p otofu-engrave
```

The expected files depend on Bravura's own metrics, which is why
`scripts/fetch-assets.sh` pins the font and the glyph registry to exact
upstream commits rather than tracking a branch.

## What is engraved today

Staves, clefs, key and time signatures, noteheads, accidentals, augmentation
dots, ledger lines, stems, flags, beams, ties, slurs, tuplets, articulations,
dynamics, hairpins, pedal marks, rests and barlines — spaced logarithmically by
note value, justified into systems, and broken across pages that fill their
height. A repeated section is dotted at both ends and shares one barline with
the section that follows it, unless the break between systems separates the
two; its first- and second-time bars are bracketed and numbered above the
topmost staff. A part spanning several staves, such as a piano, is braced and
its barlines run between the staves; a family of instruments is bracketed, sits
closer together than two families do, and carries its barlines through if the
score says so. Two noteheads a step apart straddle the stem instead of
overlapping, two voices sharing a staff part their rests, and where they sound
a unison or a second the upper voice steps aside. A key change strikes out
whatever the previous signature had and the new one does not, and every system
after the first is numbered from its opening measure.

Dynamics, hairpins and written instructions share one row per side of a staff,
placed clear of the music above and below it — which on a grand staff puts them
in the gap between the hands. Pedal marks take that row where it is free and a
row of their own where it is not, drawn as the hooked bracket that shows where
the pedal is retaken, or as the word and its cancelling sign when the source
asks for those instead.

Beams follow the source when it records them and are otherwise reconstructed
from the time signature, since most files leave the beaming implicit. A beam
may cross between the two staves of a piano, and a clef may change in the
middle of a measure, in front of the note it applies to.

Above and below the notes: octave lines with their dashes and closing hook,
fermatas over notes and rests, arpeggio signs, tremolo strokes on one chord or
between two, trills with their wavy line, mordents and turns with any
accidental they carry, and chord names in the row nearest the staff. Finger
numbers stand over or under the note, outside the staff and stacked in pitch
order on a chord, and bowing marks stand outside them. A breath mark or caesura
is set after its note, between it and the next one, and a glissando or slide is
a straight or wavy line from one notehead to the next. A run of silent measures
is gathered into one multi-measure rest.

Segno and coda signs, metronome marks (a note, its dots and the rate, in
parentheses where the source asks), rehearsal marks in a box and line brackets
with their ends turned up or down share the rows of the dynamics and written
instructions. A cue-sized note is drawn at three quarters of full size, with
its accidental, dots, stem, flag, ledger lines and, when every note of the group
is a cue, its beams; a rest stands where the source puts it rather than where
the voice would, and an accidental the source puts in parentheses is drawn
with them.

A title block stands above the first system — title, subtitle, composer,
arranger and lyricist, with the rights line at the foot of the page — and the
parts are named beside the systems, in full on the first and abbreviated after
it. A name the source breaks over several lines is set over several, and a flat
or sharp in it is drawn as the music glyph. Words sung to the music are set under their staff, one row per verse, with
hyphens through a broken word and a line after a held syllable.

Text is set out of the fonts the caller supplies: the run is first split by
which font holds each character, and each stretch is then laid out by that
font's own rules, so kerning pairs close up and ligatures are substituted. A
marking keeps the italic or bold the source asked for. A glyph that stands for
several letters still spells all of them when the text is copied out.

Not yet: guitar tablature (fret and string numbers, the `TAB` clef, bends) and
staff sizes or margins that change from page to page. Playback, notation
recognition and live MIDI input remain out of scope.

## License

MIT; see [LICENSE](LICENSE).
